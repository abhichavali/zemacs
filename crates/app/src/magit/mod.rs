//! The magit half that needs the filesystem.
//!
//! `zemacs-core` knows the buffers and nothing about git; `zemacs-git` knows git
//! and nothing about buffers; which commands there are is Lisp's
//! (`runtime/modes/magit-commands.lisp`). This is the seam. Everything arrives as
//! one [`EditorCommand::Git`], a verb and its arguments between unit separators:
//! `stage`, `show log --graph main`, `run push origin`.
//!
//! - `view.rs`: a buffer: the page it shows, what is folded, which lines that is.
//! - `look.rs`: how each of those lines is drawn.
//! - `act.rs`: what `s u x - a` do to the thing under the cursor.
//! - `write.rs`: the message or rebase list git is waiting for.
//! - here: the verbs, the threads, and the question before anything that loses
//!   work.
//!
//! **git never runs on this thread.** A page is read on one and a command run on
//! another, and what they answer is taken up in [`Magit::poll`], once a frame. But
//! a hunk staged ought to be gone from the list by the next frame and not by the
//! one after, so a quick command is *waited for*, for [`PATIENCE`]: long enough
//! for any local git, and too short for a slow disk or a hook to be felt as the
//! editor hanging. One that talks to another machine is not waited for at all.

mod act;
mod look;
mod view;
mod write;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{bail, Context, Result};
use zemacs_core::{BufferId, BufferKind, Editor, EditorCommand, Mode, PageCursor, TransientEdit};
use zemacs_git::tree::cell;
use zemacs_git::{self as git, Body, Desk, Face, Loaded, Node, Page, Ran, Side, Step, Tree};

use view::{Goto, View};
use write::Writing;

/// Between the fields of a verb, the commands of a `run`, and the items of one
/// field; and in front of an argument that somebody typed.
const FIELD: char = '\u{1f}';
const NEXT: char = '\u{1d}';
const ITEM: char = '\u{1c}';
const TYPED: char = '\u{1e}';

/// How long the frame waits for a command that ought to be instant.
const PATIENCE: Duration = Duration::from_millis(150);

/// How many commands `$` remembers.
const REMEMBERED: usize = 60;

/// How many commits a log has to begin with.
const LOG: usize = 256;

/// A command to run: git's own, one after another until one fails.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Work {
    repo: PathBuf,
    steps: Vec<Step>,
    /// What to ask first, when it is something better than what
    /// [`git::danger::question`] says about the arguments.
    question: Option<String>,
    /// A verb to run when all of it has worked.
    then: Option<String>,
    /// Say nothing when it works: what it did is on the screen.
    quiet: bool,
}

impl Work {
    fn new(repo: &Path, steps: Vec<Step>) -> Work {
        Work { repo: repo.to_path_buf(), steps, quiet: true, ..Default::default() }
    }

    fn asking(self, question: String) -> Work {
        Work { question: Some(question), ..self }
    }

    fn question(&self) -> Option<String> {
        self.question.clone().or_else(|| {
            self.steps.iter().find_map(|s| match s {
                Step::Git { argv, .. } => git::danger::question(&self.repo, argv),
                Step::Trash(paths) => Some(format!("Move {} files to the trash?", paths.len())),
            })
        })
    }
}

/// A command that is running.
struct Job {
    id: u64,
    repo: PathBuf,
    shown: String,
    then: Option<String>,
    quiet: bool,
    desk: Option<Arc<Desk>>,
    pid: Arc<AtomicU32>,
    /// What it was asked to do, for the message buffer to show a diff of.
    steps: Vec<Step>,
    /// Its message was not written on purpose, so its failing is no news.
    given_up: bool,
}

/// What a thread has to say.
enum News {
    Page { buffer: BufferId, asked: u64, page: Result<Loaded> },
    Inside { buffer: BufferId, ident: String, tree: Result<Tree> },
    /// git wants this file written.
    Edit { job: u64, path: PathBuf },
    Ran { job: u64, ran: Ran },
    Done { job: u64 },
}

/// A file to open: where it is and which line. The app opens files; magit asks.
pub struct Visit {
    pub path: PathBuf,
    pub line: Option<usize>,
}

pub struct Magit {
    views: Vec<View>,
    jobs: Vec<Job>,
    tell: Sender<News>,
    news: Receiver<News>,
    serial: u64,
    /// Every command run, oldest first, and the repository it was run in.
    log: VecDeque<(PathBuf, Ran)>,
    /// What a `yes` would run.
    asked: Option<Work>,
    /// Keys about a section pressed while its page was being read again.
    waiting: VecDeque<String>,
    writing: Option<Writing>,
    /// Messages given up on or refused by a hook, for `M-p` to bring back.
    drafts: Vec<String>,
    /// An old version of a file on screen, and the buffer it was opened from.
    blobs: Vec<(BufferId, BufferId)>,
    pub open: Vec<Visit>,
    /// Commands for the app to carry out, in order.
    pub wants: Vec<EditorCommand>,
    /// The live buffer when last looked, to notice arriving in one of ours.
    live: BufferId,
    /// The index and HEAD of each repository on screen, as last seen.
    stamps: Vec<(PathBuf, PathBuf, Option<SystemTime>)>,
}

impl Default for Magit {
    fn default() -> Self {
        let (tell, news) = channel();
        Magit {
            views: Vec::new(),
            jobs: Vec::new(),
            tell,
            news,
            serial: 0,
            log: VecDeque::new(),
            asked: None,
            waiting: VecDeque::new(),
            writing: None,
            drafts: Vec::new(),
            blobs: Vec::new(),
            open: Vec::new(),
            wants: Vec::new(),
            live: 0,
            stamps: Vec::new(),
        }
    }
}

impl Magit {
    /// Carry out a verb. A command that can lose work asks first; every way in,
    /// from a key, `M-x` or Lisp, comes through here, and what is asked about is
    /// decided on the command itself in [`Magit::offer`].
    pub fn run(&mut self, editor: &mut Editor, verb: &str) {
        if let Err(e) = self.try_run(editor, verb) {
            editor.apply(EditorCommand::Message(format!("magit: {e:#}")));
        }
    }

    /// The far side of a `yes`: the command that was asked about, whatever this
    /// says it is.
    pub fn run_confirmed(&mut self, editor: &mut Editor, _verb: &str) {
        if let Some(work) = self.asked.take() {
            self.launch(editor, work);
        }
    }

    fn try_run(&mut self, editor: &mut Editor, verb: &str) -> Result<()> {
        let mut fields = verb.split(FIELD);
        let name = fields.next().unwrap_or("");
        let f: Vec<&str> = fields.collect();
        let at = |i: usize| f.get(i).copied().unwrap_or("");
        let list = |i: usize| -> Vec<String> { at(i).split(ITEM).filter(|s| !s.is_empty()).map(str::to_string).collect() };
        // A section named by the cursor means nothing on a page that is about to
        // be replaced. It is a moment; the key waits it out.
        let about = ["stage", "unstage", "discard", "reverse", "apply"].contains(&name);
        if about && self.view(editor).is_some_and(View::is_behind) {
            self.waiting.push_back(verb.to_string());
            return Ok(());
        }
        match name {
            "status" => {
                let from = match at(0) {
                    "" => self.locate(editor),
                    path => git::repo_root(Path::new(path)).with_context(|| format!("{path} is not in a git repository")),
                };
                match from {
                    Ok(repo) => self.show(editor, &repo, Page::Status { args: vec![] })?,
                    // Emacs' magit offers this too, and it is the one thing there
                    // is to do in a directory with no repository.
                    Err(e) => match self.directory(editor) {
                        Some(dir) if at(0).is_empty() => {
                            let then = format!("status{FIELD}{}", dir.display());
                            let work = Work { then: Some(then), ..Work::new(&dir, vec![Step::git(["init"])]) };
                            self.offer(editor, work.asking(format!("No repository here. Make one in {}?", dir.display())));
                        }
                        _ => return Err(e),
                    },
                }
            }
            "show" => {
                let repo = self.locate(editor)?;
                let files = |i: usize| -> Vec<String> { list(i).iter().map(|p| within(&repo, p)).collect() };
                let page = match at(0) {
                    "log" => Page::Log { args: list(1), revs: list(2), files: files(3) },
                    "revision" => Page::Commit { rev: at(1).into(), args: list(2), files: files(3) },
                    "diff" => Page::Diff { range: list(1), args: list(2), files: files(3) },
                    "stash" => Page::Stash { name: at(1).into(), args: list(2) },
                    "stashes" => Page::Stashes,
                    "reflog" => Page::Reflog { of: at(1).into() },
                    "refs" => Page::Refs,
                    "cherry" => Page::Cherry { upstream: at(1).into(), head: at(2).into() },
                    "blame" => Page::Blame { rev: at(1).into(), file: within(&repo, at(2)) },
                    "process" => return self.show_processes(editor, &repo),
                    other => bail!("no such page: {other}"),
                };
                let line = (at(0) == "blame").then(|| at(3).parse().ok()).flatten();
                self.show_at(editor, &repo, page, line)?;
            }
            "run" => {
                let work = self.read_work(editor, &f)?;
                self.offer(editor, work);
            }
            "go" => bail!("nothing was asked"),
            "refresh" => {
                if let Some(i) = self.index(editor) {
                    self.read(i);
                    self.settle(editor, |m, _| !m.views[i.min(m.views.len() - 1)].is_behind());
                } else {
                    self.stale(None);
                }
            }
            "refresh-all" => {
                self.stale(None);
                self.freshen(editor);
                self.settle(editor, |m, _| !m.views.iter().any(View::is_behind));
            }
            // The arguments of the page there is, changed: `L` in a log, `D` in a
            // diff. With none given, what they are now.
            "args" => {
                let (args, files) = (list(0), f.get(1).map(|_| list(1)));
                let i = self.index(editor).context("this is not a page of magit's")?;
                let repo = self.views[i].repo.clone();
                let page = self.views[i].page.as_mut().context("this page has no arguments")?;
                *page.args_mut().context("this page has no arguments")? = args;
                if let (Some(files), Page::Log { files: old, .. } | Page::Diff { files: old, .. }) = (files, page) {
                    *old = files.iter().map(|p| within(&repo, p)).collect();
                }
                self.again(editor, i);
            }
            "context" => {
                let i = self.index(editor).context("this is not a page of magit's")?;
                let log = self.views[i].kind() == "log";
                let args = self.views[i].page.as_mut().and_then(Page::args_mut).context("there is no diff here")?;
                // Around a commit, more context is more commits.
                if log {
                    let now = args.iter().find_map(|a| a.strip_prefix("-n")?.parse::<usize>().ok()).unwrap_or(LOG);
                    args.retain(|a| !a.starts_with("-n") || a.starts_with("-no"));
                    args.push(format!("-n{}", match at(0) {
                        "+" => now * 2,
                        "-" => (now / 2).max(1),
                        _ => LOG,
                    }));
                    self.again(editor, i);
                    return Ok(());
                }
                let now = args.iter().find_map(|a| a.strip_prefix("-U")?.parse::<usize>().ok()).unwrap_or(3);
                args.retain(|a| !a.starts_with("-U"));
                let next = match at(0) {
                    "+" => now + 1,
                    "-" => now.saturating_sub(1),
                    _ => 3,
                };
                if next != 3 {
                    args.push(format!("-U{next}"));
                }
                self.again(editor, i);
            }

            "toggle" | "cycle" | "cycle-all" | "level" | "level-all" => self.fold(editor, name, at(0))?,
            "next" | "previous" | "next-sibling" | "previous-sibling" | "up" | "jump" => self.motion(editor, name, at(0))?,
            "visit" | "visit-worktree" => self.visit(editor, name == "visit-worktree")?,
            "quit" => self.quit(editor),
            "back" | "forward" => {
                let i = self.index(editor).context("this is not a page of magit's")?;
                let v = &mut self.views[i];
                let next = if name == "back" { v.past.pop() } else { v.future.pop() };
                let (next, row) = next.with_context(|| format!("nothing to go {name} to"))?;
                let old = (v.page.replace(next).context("no page")?, editor.buffer.cursor_line_col().0);
                if name == "back" { v.future.push(old) } else { v.past.push(old) }
                v.goto = Some(Goto::Row(row));
                v.shown = 0;
                self.again(editor, i);
            }

            "stage" | "unstage" | "discard" | "reverse" | "apply" => {
                let v = self.view(editor).context("this is not a page of magit's")?;
                let targets = v.targets(editor)?;
                let kinds: Vec<&str> = targets.iter().filter_map(|t| if let act::Target::Thing(k) = t { Some(*k) } else { None }).collect();
                if let (Some(kind), false) = (kinds.first(), matches!(name, "stage" | "unstage")) {
                    // Not a change but a thing: a branch, a stash, a commit. What
                    // deleting or applying one of those is, Lisp knows.
                    let f = match name {
                        "discard" => "magit-delete-thing",
                        "reverse" => "magit-revert-no-commit",
                        _ => "magit-apply-thing",
                    };
                    let _ = kind;
                    self.wants.push(EditorCommand::CallLisp(format!("(zemacs::{f})")));
                    return Ok(());
                }
                let work = match name {
                    "stage" => v.stage(&targets)?,
                    "unstage" => v.unstage(&targets)?,
                    "discard" => v.discard(&targets)?,
                    "reverse" => v.reverse(&targets)?,
                    _ => v.reapply(&targets)?,
                };
                if editor.mode.is_visual() {
                    editor.apply(EditorCommand::SetMode(Mode::Normal));
                }
                self.offer(editor, work);
            }
            "stage-all" => {
                let work = Work::new(&self.locate(editor)?, vec![Step::git(["add", "-u", "."])]);
                self.offer(editor, work);
            }
            "unstage-all" => {
                let work = Work::new(&self.locate(editor)?, vec![Step::git(["reset", "-q"])]);
                self.offer(editor, work);
            }

            "commit-finish" | "rebase-finish" => self.finish_writing(editor, true)?,
            "commit-cancel" | "rebase-cancel" => self.finish_writing(editor, false)?,
            "message-older" => self.other_message(editor, 1)?,
            "message-newer" => self.other_message(editor, -1)?,

            // An old version of a file, to read: `blob REV PATH LINE`.
            "blob" => {
                let repo = self.locate(editor)?;
                self.show_blob(editor, &repo, at(0), &within(&repo, at(1)), at(2).parse().ok())?;
            }
            "blame-parent" => {
                let i = self.index(editor).context("this is not a blame")?;
                let v = &self.views[i];
                let n = v.node_at(editor).map(|n| &v.tree.nodes[n]).filter(|n| n.kind == "chunk").context("no commit here")?;
                let (hash, file) = n.data[1].split_once(' ').context("the file begins with this commit")?;
                let line = n.data[0].parse().ok();
                let page = Page::Blame { rev: hash.into(), file: file.into() };
                let repo = v.repo.clone();
                self.show_at(editor, &repo, page, line)?;
            }
            "kill" => {
                let running = |j: &&Job| j.pid.load(Ordering::Relaxed) != 0;
                let here = self.view(editor).filter(|v| v.kind() == "process").and_then(|v| Some(&v.tree.nodes[v.node_at(editor)?].value));
                let job = self.jobs.iter().filter(running).find(|j| here.is_some_and(|h| *h == format!("job {}", j.id)));
                let job = job.or(self.jobs.iter().rev().find(running)).context("nothing is running")?;
                // Its own process, which this program started and has not reaped:
                // the number is still that child's.
                unsafe { libc::kill(job.pid.load(Ordering::Relaxed) as i32, libc::SIGTERM) };
                editor.apply(EditorCommand::Message(format!("stopped {}", job.shown)));
            }
            other => bail!("no such verb: {other}"),
        }
        Ok(())
    }

    // ------------------------------------------------------------ running

    /// `run OPTIONS ARG… | ARG…`, as Lisp writes one.
    fn read_work(&self, editor: &Editor, fields: &[&str]) -> Result<Work> {
        let mut work = Work::default();
        for option in fields.first().copied().unwrap_or("").split(ITEM) {
            match option.split_once('=') {
                Some(("then", verb)) => work.then = Some(verb.replace(NEXT, &FIELD.to_string())),
                Some(("in", dir)) => work.repo = PathBuf::from(dir),
                Some(("ask", question)) => work.question = Some(question.into()),
                _ => work.quiet |= option == "quiet",
            }
        }
        if work.repo.as_os_str().is_empty() {
            work.repo = self.locate(editor)?;
        }
        let rest = fields.get(1..).unwrap_or(&[]).join(&FIELD.to_string());
        for command in rest.split(NEXT) {
            let argv: Vec<String> = command
                .split(FIELD)
                .map(|a| match a.strip_prefix(TYPED) {
                    // Somebody typed this where a name was wanted, so it is not
                    // a switch whatever it looks like.
                    Some(name) if name.starts_with('-') || name.is_empty() => bail!("{name:?} is not a name"),
                    Some(name) => Ok(name.to_string()),
                    None => Ok(a.to_string()),
                })
                .collect::<Result<_>>()?;
            if argv.iter().all(String::is_empty) {
                bail!("no command to run");
            }
            work.steps.push(Step::git(argv));
        }
        Ok(work)
    }

    /// Run `work`, having asked first if it can lose something.
    fn offer(&mut self, editor: &mut Editor, work: Work) {
        match work.question() {
            None => self.launch(editor, work),
            Some(question) => {
                self.asked = Some(work);
                let yes = EditorCommand::Confirmed(Box::new(EditorCommand::Git("go".into())));
                editor.confirm(&question, yes);
            }
        }
    }

    fn launch(&mut self, editor: &mut Editor, mut work: Work) {
        let remote = zemacs_tramp::parse(&work.repo.to_string_lossy()).is_some();
        if remote && self.write_here(editor, &mut work) {
            return;
        }
        self.serial += 1;
        let id = self.serial;
        // Not over ssh: the file it would name is on the other machine.
        let desk = if remote { None } else { Desk::new().ok().map(Arc::new) };
        let job = Job {
            id,
            repo: work.repo.clone(),
            shown: work.steps.first().map(Step::shown).unwrap_or_default(),
            then: work.then,
            quiet: work.quiet,
            desk: desk.clone(),
            pid: Arc::default(),
            steps: work.steps.clone(),
            given_up: false,
        };
        let far = job.steps.iter().any(Step::is_far);
        let (pid, tell, repo, steps) = (job.pid.clone(), self.tell.clone(), work.repo, work.steps);
        let shown = job.shown.clone();
        self.jobs.push(job);
        std::thread::spawn(move || {
            for step in &steps {
                let edit = |path| {
                    let _ = tell.send(News::Edit { job: id, path });
                    zemacs_core::wake();
                };
                let ran = git::exec::step(&repo, step, desk.as_ref(), &pid, edit);
                let ok = ran.ok();
                let _ = tell.send(News::Ran { job: id, ran });
                if !ok {
                    break;
                }
            }
            let _ = tell.send(News::Done { job: id });
            zemacs_core::wake();
        });
        if !far {
            self.settle(editor, |m, _| {
                let running = m.jobs.iter().any(|j| j.id == id) && m.writing.as_ref().is_none_or(|w| w.job != id);
                !running && !m.views.iter().any(View::is_behind)
            });
        }
        if self.jobs.iter().any(|j| j.id == id) && self.writing.is_none() {
            editor.apply(EditorCommand::Status(format!("{shown} …")));
        }
    }

    /// Take up news until `done`, or until the frame has waited long enough.
    fn settle(&mut self, editor: &mut Editor, done: impl Fn(&Self, &Editor) -> bool) {
        let until = Instant::now() + PATIENCE;
        loop {
            while let Ok(news) = self.news.try_recv() {
                self.take(editor, news);
            }
            if done(self, editor) {
                return;
            }
            match self.news.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(news) => self.take(editor, news),
                Err(_) => return,
            }
        }
    }

    fn take(&mut self, editor: &mut Editor, news: News) {
        match news {
            News::Page { buffer, asked, page } => {
                let Some(i) = self.views.iter().position(|v| v.buffer == buffer && v.asked == asked) else { return };
                let first = self.views[i].shown == 0;
                self.views[i].shown = asked;
                match page {
                    Ok(page) => {
                        let v = &mut self.views[i];
                        v.of = if page.of.is_empty() { v.page.as_ref().map(Page::of).unwrap_or_default() } else { page.of };
                        let missing = v.adopt(page.tree);
                        v.draw(editor, if first { PageCursor::First } else { PageCursor::Keep });
                        for (ident, kind, value) in missing {
                            self.read_inside(i, ident, kind, value);
                        }
                        if editor.buffer.id == buffer {
                            editor.apply(EditorCommand::Transient(TransientEdit::Context(page.context.join(" "))));
                        }
                    }
                    Err(e) => {
                        let why = format!("{e:#}");
                        if first {
                            let v = &mut self.views[i];
                            let head = vec![cell(why.lines().next().unwrap_or(""), Face::Error)];
                            v.tree = Tree { nodes: vec![Node { kind: "note", head, ..Default::default() }], ..Default::default() };
                            v.draw(editor, PageCursor::First);
                        }
                        editor.apply(EditorCommand::Message(why));
                    }
                }
            }
            News::Inside { buffer, ident, tree } => {
                let Some(v) = self.views.iter_mut().find(|v| v.buffer == buffer) else { return };
                match tree {
                    Ok(tree) => {
                        v.fill(ident, tree);
                        v.draw(editor, PageCursor::Keep);
                    }
                    Err(e) => editor.apply(EditorCommand::Message(format!("magit: {e:#}"))),
                }
            }
            News::Edit { job, path } => self.begin_writing(editor, job, path),
            News::Ran { job, ran } => {
                let Some(job) = self.jobs.iter_mut().find(|j| j.id == job) else { return };
                if !ran.ok() {
                    job.then = None;
                }
                let said = ran.say();
                if job.given_up && !ran.ok() {
                    editor.apply(EditorCommand::Message("given up; M-p in the next message brings this one back".into()));
                } else if !ran.ok() {
                    editor.apply(EditorCommand::Message(format!("{}  ($ shows all of it)", if said.is_empty() { format!("{} failed", ran.shown) } else { said })));
                } else if !job.quiet {
                    editor.apply(EditorCommand::Message(if said.is_empty() { format!("{}: done", ran.shown) } else { said }));
                }
                self.log.push_back((job.repo.clone(), ran));
                while self.log.len() > REMEMBERED {
                    self.log.pop_front();
                }
            }
            News::Done { job } => {
                let Some(at) = self.jobs.iter().position(|j| j.id == job) else { return };
                let job = self.jobs.remove(at);
                self.stop_writing(editor, job.id);
                self.stale(Some(&job.repo));
                self.freshen(editor);
                if let Some(then) = job.then {
                    self.run(editor, &then);
                }
            }
        }
    }

    // -------------------------------------------------------------- pages

    /// The repository a command is about: the one this page is of, or the one
    /// the nearest file is in.
    fn locate(&self, editor: &Editor) -> Result<PathBuf> {
        if let Some(s) = &editor.buffer.sections {
            return Ok(s.root.clone());
        }
        if let Some(w) = self.writing.as_ref().filter(|w| w.buffer == editor.buffer.id) {
            return Ok(w.repo.clone());
        }
        let from = self.directory(editor).context("no directory to look for a repository in")?;
        git::repo_root(&from).with_context(|| format!("{} is not in a git repository", from.display()))
    }

    /// Where a command with no repository to run in runs.
    fn directory(&self, editor: &Editor) -> Option<PathBuf> {
        let near = editor.nearest_path().map(|p| match p.is_dir() || zemacs_tramp::parse(&p.to_string_lossy()).is_some() {
            true => p,
            false => p.parent().map(Path::to_path_buf).unwrap_or(p),
        });
        near.filter(|p| !p.as_os_str().is_empty()).or_else(|| std::env::current_dir().ok())
    }

    fn index(&self, editor: &Editor) -> Option<usize> {
        self.views.iter().position(|v| v.buffer == editor.buffer.id)
    }

    fn view(&self, editor: &Editor) -> Option<&View> {
        self.index(editor).map(|i| &self.views[i])
    }

    fn show(&mut self, editor: &mut Editor, repo: &Path, page: Page) -> Result<()> {
        self.show_at(editor, repo, page, None)
    }

    /// Show `page` in the buffer for its kind, and wait a moment for it.
    fn show_at(&mut self, editor: &mut Editor, repo: &Path, page: Page, line: Option<usize>) -> Result<()> {
        let i = self.place(editor, repo, Some(page));
        self.views[i].goto = line.map(Goto::Line);
        self.read(i);
        let buffer = self.views[i].buffer;
        self.settle(editor, |m, _| m.views.iter().find(|v| v.buffer == buffer).is_none_or(|v| !v.is_behind()));
        Ok(())
    }

    /// The view for a page, on screen, with the page set and not yet read.
    fn place(&mut self, editor: &mut Editor, repo: &Path, page: Option<Page>) -> usize {
        let kind = page.as_ref().map_or("process", Page::kind);
        let from = editor.buffer.id;
        if let Some(i) = self.views.iter().position(|v| v.repo == repo && v.kind() == kind) {
            editor.switch_buffer_id(self.views[i].buffer);
            let v = &mut self.views[i];
            if v.buffer != from {
                v.from = Some(from);
            }
            if v.page != page {
                let row = editor.buffer.cursor_line_col().0;
                v.past.extend(std::mem::replace(&mut v.page, page).map(|old| (old, row)));
                v.future.clear();
                v.shown = 0;
                v.asked = 0;
            } else if v.page.as_ref().is_none_or(|p| !matches!(p, Page::Status { .. })) {
                v.goto = None;
            }
            self.live = self.views[i].buffer;
            return i;
        }
        let of = repo.file_name().map_or_else(|| repo.display().to_string(), |n| n.to_string_lossy().into_owned());
        let title = if kind == "status" { "magit".to_string() } else { format!("magit-{kind}") };
        let mut name = format!("{title}: {of}");
        // Two checkouts of one project have the same name and are not the same.
        if self.views.iter().any(|v| editor.buffer_by_id(v.buffer).is_some_and(|b| b.name() == name)) {
            name = format!("{title}: {}", repo.display());
        }
        let buffer = editor.show_named(BufferKind::Magit, Some(&name), "");
        editor.buffer.major_mode = format!("magit-{kind}-mode");
        editor.buffer.line_numbers = Some(false);
        editor.apply(EditorCommand::SetMinorMode("magit-mode".into(), true));
        let mut view = View::new(buffer, repo.to_path_buf(), page);
        view.from = Some(from).filter(|&f| f != buffer);
        self.live = buffer;
        self.views.push(view);
        self.views.len() - 1
    }

    /// Read view `i`'s page again, on a thread.
    fn read(&mut self, i: usize) {
        let v = &mut self.views[i];
        v.stale = false;
        let Some(page) = v.page.clone() else { return };
        // What a commit contains is for ever. What a stash or a branch does is
        // under a name that may now be another's.
        v.inside.retain(|ident, _| ident.rsplit('/').next().is_some_and(|last| last.starts_with("commit:")));
        self.serial += 1;
        v.asked = self.serial;
        let (tell, repo, buffer, asked) = (self.tell.clone(), v.repo.clone(), v.buffer, v.asked);
        std::thread::spawn(move || {
            let page = git::pages::load(&repo, &page);
            let _ = tell.send(News::Page { buffer, asked, page });
            zemacs_core::wake();
        });
    }

    fn read_inside(&mut self, i: usize, ident: String, kind: &'static str, value: String) {
        let v = &self.views[i];
        let (tell, repo, buffer) = (self.tell.clone(), v.repo.clone(), v.buffer);
        std::thread::spawn(move || {
            let tree = git::pages::insides(&repo, kind, &value);
            let _ = tell.send(News::Inside { buffer, ident, tree });
            zemacs_core::wake();
        });
    }

    /// Read the page again with what has just been changed about it.
    fn again(&mut self, editor: &mut Editor, i: usize) {
        self.read(i);
        let buffer = self.views[i].buffer;
        self.settle(editor, |m, _| m.views.iter().find(|v| v.buffer == buffer).is_none_or(|v| !v.is_behind()));
    }

    /// Mark the pages of `repo`, or every one, as out of date.
    fn stale(&mut self, repo: Option<&Path>) {
        for v in &mut self.views {
            v.stale |= repo.is_none_or(|r| v.repo == r);
        }
    }

    /// Read again the pages that are out of date and can be seen.
    fn freshen(&mut self, editor: &mut Editor) {
        let shown: Vec<BufferId> =
            std::iter::once(editor.buffer.id).chain(editor.frames.iter().flat_map(|f| f.windows.iter().map(|w| w.buffer))).collect();
        for i in 0..self.views.len() {
            if !self.views[i].stale || !shown.contains(&self.views[i].buffer) {
                continue;
            }
            if self.views[i].page.is_none() {
                self.views[i].stale = false;
                self.draw_processes(editor, i);
            } else {
                self.read(i);
            }
        }
    }

    /// Once a frame: what the threads have answered, and what has changed under
    /// the pages on screen.
    pub fn poll(&mut self, editor: &mut Editor) {
        while let Ok(news) = self.news.try_recv() {
            self.take(editor, news);
        }
        if self.views.is_empty() && self.writing.is_none() {
            return;
        }
        self.views.retain(|v| editor.buffer_by_id(v.buffer).is_some_and(|b| b.kind == BufferKind::Magit));
        // Coming back to a page is worth another look at the repository, unless
        // that is a journey over ssh.
        let live = editor.buffer.id;
        if std::mem::replace(&mut self.live, live) != live {
            if let Some(v) = self.views.iter_mut().find(|v| v.buffer == live && v.shown != 0) {
                v.stale |= zemacs_tramp::parse(&v.repo.to_string_lossy()).is_none();
            }
        }
        self.freshen(editor);
        for v in &mut self.views {
            if v.resized(editor) && v.shown != 0 {
                v.draw(editor, PageCursor::Keep);
            }
        }
        self.watch_writing(editor);
        if !self.waiting.is_empty() && self.view(editor).is_none_or(|v| !v.is_behind()) {
            for verb in std::mem::take(&mut self.waiting) {
                self.run(editor, &verb);
            }
        }
    }

    /// The files whose changing means a page is out of date.
    pub fn watched(&self) -> Vec<PathBuf> {
        self.stamps.iter().map(|(_, file, _)| file.clone()).collect()
    }

    /// Every few seconds, and when the watcher says one of [`Magit::watched`]
    /// moved: a commit made in a terminal belongs on the page too.
    pub fn sweep(&mut self) {
        let mut repos: Vec<&PathBuf> = self.views.iter().map(|v| &v.repo).filter(|r| zemacs_tramp::parse(&r.to_string_lossy()).is_none()).collect();
        repos.sort_unstable();
        repos.dedup();
        let mut moved: Vec<PathBuf> = Vec::new();
        let mut next = Vec::new();
        for repo in repos {
            // ponytail: the main working tree's own files. A linked worktree has
            // them elsewhere and is only read again when something here runs or
            // the page is come back to; `git rev-parse --git-path` is the way in.
            for name in ["index", "HEAD", "logs/HEAD"] {
                let file = repo.join(".git").join(name);
                let now = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
                let old = self.stamps.iter().find(|(_, f, _)| *f == file);
                if old.is_some_and(|(.., was)| *was != now) {
                    moved.push(repo.clone());
                }
                next.push((repo.clone(), file, now));
            }
        }
        self.stamps = next;
        for repo in moved {
            // A command of ours moves them as it goes, and reads the pages again
            // when it is done.
            if !self.jobs.iter().any(|j| j.repo == repo) {
                self.stale(Some(&repo));
            }
        }
    }

    /// The file in the live buffer was saved: a list of changes is out of date.
    pub fn saved(&mut self, editor: &Editor) {
        let Some(path) = editor.buffer.path.as_deref().filter(|_| !editor.buffer.modified) else { return };
        for v in &mut self.views {
            v.stale |= path.starts_with(&v.repo) && matches!(v.page, Some(Page::Status { .. } | Page::Diff { .. }));
        }
    }

    // ------------------------------------------- folding and moving about

    fn fold(&mut self, editor: &mut Editor, how: &str, level: &str) -> Result<()> {
        let i = self.index(editor).context("this is not a page of magit's")?;
        let here = self.views[i].node_at(editor);
        let v = &mut self.views[i];
        let level = level.parse::<usize>().unwrap_or(1).max(1);
        let mut later = None;
        match how {
            "toggle" => {
                // On a line with nothing in it to fold, the thing it is in.
                let at = here.and_then(|n| v.tree.ancestors(n).find(|&n| v.tree.can_open(n))).context("nothing to open here")?;
                let open = !v.tree.is_open(at, &v.open);
                v.open.insert(v.tree.ident(at), open);
                if open && v.tree.nodes[at].body == Body::Later {
                    later = Some(at);
                }
            }
            "cycle" => {
                let at = here.context("nothing here")?;
                let level = next_level(v, &[at]);
                v.tree.show_level(at, level, &mut v.open);
            }
            "level" => {
                // A level is counted from the top of the page and shown around
                // the cursor: 2 anywhere in a file closes that file, and leaves
                // the one beside it.
                let mut at = here.context("nothing here")?;
                while v.tree.depth(at) + 1 > level {
                    at = v.tree.nodes[at].parent.context("nothing here")?;
                }
                v.tree.show_level(at, level - v.tree.depth(at), &mut v.open);
            }
            _ => {
                let tops: Vec<usize> = v.tree.children(None).filter(|&n| v.tree.can_open(n)).collect();
                let level = if how == "cycle-all" { next_level(v, &tops) } else { level };
                for top in tops {
                    v.tree.show_level(top, level, &mut v.open);
                }
            }
        }
        // Nothing unread is opened by a level: a log of two hundred commits
        // would ask git for two hundred diffs.
        for n in 0..v.tree.nodes.len() {
            if v.tree.nodes[n].body == Body::Later && later != Some(n) {
                v.open.remove(&v.tree.ident(n));
            }
        }
        if let Some(at) = later {
            let (ident, kind, value) = (v.tree.ident(at), v.tree.nodes[at].kind, v.tree.nodes[at].value.clone());
            if let Some(sub) = v.inside.get(&ident).cloned() {
                v.fill(ident, sub);
            } else {
                self.read_inside(i, ident.clone(), kind, value);
                self.settle(editor, |m, _| m.views.get(i).is_none_or(|v| v.inside.contains_key(&ident)));
            }
        }
        let v = &mut self.views[i];
        v.refold();
        // On the heading of what was closed, and where it was otherwise.
        let still = here.filter(|_| v.line_at(editor).is_some());
        let row = editor.buffer.cursor_line_col().0;
        let same = here.and_then(|n| v.row_of(n)).is_some_and(|r| r <= row);
        let cursor = match still.or(here) {
            Some(n) if !same || !v.tree.is_open(n, &v.open) => v.heading(n),
            _ => PageCursor::Keep,
        };
        v.draw(editor, cursor);
        editor.ensure_cursor_visible();
        Ok(())
    }

    fn motion(&mut self, editor: &mut Editor, how: &str, to: &str) -> Result<()> {
        let v = self.view(editor).context("this is not a page of magit's")?;
        let row = editor.buffer.cursor_line_col().0;
        let headings = || v.lines.iter().enumerate().filter(|(_, l)| l.node.is_some() && l.at == 0);
        let here = v.lines.get(row).and_then(|l| l.node);
        let sibling = |back: bool| {
            // Up a level when there is none on this one, so that `M-n` from the
            // last hunk of a file is the next file.
            let mut at = here?;
            loop {
                let all: Vec<usize> = v.tree.children(v.tree.nodes[at].parent).filter(|&n| v.row_of(n).is_some()).collect();
                let i = all.iter().position(|&n| n == at)?;
                let next = if back { i.checked_sub(1).map(|i| all[i]) } else { all.get(i + 1).copied() };
                match next {
                    Some(n) => return v.row_of(n),
                    None => at = v.tree.nodes[at].parent?,
                }
            }
        };
        let row = match how {
            "next" => headings().map(|(r, _)| r).find(|&r| r > row),
            "previous" => headings().map(|(r, _)| r).filter(|&r| r < row).last(),
            "next-sibling" => sibling(false),
            "previous-sibling" => sibling(true),
            "up" => here.and_then(|n| v.tree.nodes[n].parent).and_then(|p| v.row_of(p)),
            _ => {
                let mut found = headings().filter(|(_, l)| v.tree.nodes[l.node.expect("a heading")].kind == to).map(|(r, _)| r);
                // Pressed again, the next of the kind: a page has two lists of
                // unpushed commits when it has two places to push to.
                let all: Vec<usize> = found.by_ref().collect();
                let next = all.iter().find(|&&r| r > row).or(all.first()).copied();
                Some(next.with_context(|| format!("nothing {to} here"))?)
            }
        };
        let row = row.with_context(|| if how == "up" { "at the top already" } else { "no more sections" })?;
        editor.buffer.cursor = editor.buffer.row_start(row);
        editor.ensure_cursor_visible();
        Ok(())
    }

    /// `q`: back where the page was opened from. A blame of a blame goes back one.
    fn quit(&mut self, editor: &mut Editor) {
        let Some(i) = self.index(editor) else {
            // An old version of a file, which is no view of ours.
            if editor.buffer.sections.is_some() {
                let blob = editor.buffer.id;
                if let Some(from) = self.blob_from(blob).filter(|&b| editor.buffer_by_id(b).is_some()) {
                    editor.switch_buffer_id(from);
                }
                close(editor, blob);
                editor.apply(EditorCommand::Status(String::new()));
            }
            return;
        };
        let v = &mut self.views[i];
        if let (Some(Page::Blame { .. }), Some((back, row))) = (&v.page, v.past.pop()) {
            v.page = Some(back);
            v.goto = Some(Goto::Row(row));
            v.shown = 0;
            self.again(editor, i);
            return;
        }
        // The line a blame is left on is the line of the file.
        let line = matches!(&v.page, Some(Page::Blame { rev, .. }) if rev.is_empty())
            .then(|| editor.buffer.cursor_line_col().0)
            .map(|row| v.lines[..row.min(v.lines.len())].iter().filter(|l| l.at > 0).count());
        v.past.clear();
        let from = v.from.filter(|&b| editor.buffer_by_id(b).is_some());
        match from {
            Some(b) => {
                editor.switch_buffer_id(b);
                if let Some(line) = line {
                    let b = &mut editor.buffer;
                    b.cursor = b.line_start(line.min(b.len_lines().saturating_sub(1)));
                    editor.ensure_cursor_visible();
                }
            }
            None => editor.apply(EditorCommand::ShowDashboard),
        }
        // Where it went is on the screen.
        editor.apply(EditorCommand::Status(String::new()));
    }

    // ----------------------------------------------------------- visiting

    /// `RET`: the file on this line of a diff, the commit, the branch's log.
    fn visit(&mut self, editor: &mut Editor, worktree: bool) -> Result<()> {
        let v = self.view(editor).context("this is not a page of magit's")?;
        let line = v.line_at(editor).context("nothing here")?;
        let at = line.at;
        let node = line.node.context("nothing here")?;
        let (repo, n) = (v.repo.clone(), &v.tree.nodes[node]);
        let show = |page: Page| (repo.clone(), page);
        let (repo, page) = match n.kind {
            "file" | "hunk" => {
                let path = n.path.clone().context("no file here")?;
                let diff = v.tree.ancestors(node).find_map(|i| v.tree.nodes[i].diff).map(|d| &v.tree.diffs[d]);
                // The line under the cursor, on the side of the diff it is on.
                let place = match (&n.body, diff) {
                    (Body::Hunk(_, h), Some(d)) => Some(line_in(&d.hunks[*h].body, at)),
                    (_, Some(d)) => d.hunks.first().map(|h| line_in(&h.body, 0)),
                    _ => None,
                };
                let line = place.map(|(line, _)| line);
                let gone = place.is_some_and(|(_, gone)| gone);
                let rev = match (&v.page, diff.map(|d| d.side)) {
                    _ if worktree => None,
                    (_, Some(Side::Unstaged | Side::Staged) | None) => None,
                    // Inside a commit of a list, the commit is what is above it.
                    _ => {
                        let outer = v.tree.ancestors(node).find(|&i| matches!(v.tree.nodes[i].kind, "commit" | "stash" | "branch"));
                        match (outer, &v.page) {
                            (Some(i), _) => Some(v.tree.nodes[i].value.clone()),
                            (None, Some(Page::Commit { .. } | Page::Stash { .. })) => Some(v.of.clone()),
                            (None, Some(Page::Diff { range, .. })) => range.last().filter(|r| *r != "HEAD").map(|r| r.rsplit("..").next().unwrap_or(r).trim_start_matches('.').to_string()),
                            _ => None,
                        }
                    }
                };
                match rev {
                    Some(rev) => {
                        let rev = if gone || diff.is_some_and(|d| d.what == "deleted") { format!("{rev}^") } else { rev };
                        self.show_blob(editor, &repo, &rev, &path.to_string_lossy(), line)?;
                    }
                    None => {
                        let file = repo.join(&path);
                        if zemacs_tramp::parse(&repo.to_string_lossy()).is_none() && !file.exists() {
                            bail!("{} is not in the working tree", path.display());
                        }
                        self.open.push(Visit { path: file, line });
                    }
                }
                return Ok(());
            }
            "commit" | "chunk" | "message" => {
                if n.value.bytes().all(|b| b == b'0') {
                    bail!("not committed yet");
                }
                show(Page::Commit { rev: n.value.clone(), args: vec![], files: vec![] })
            }
            "stash" => show(Page::Stash { name: n.value.clone(), args: vec![] }),
            "branch" | "tag" => show(Page::Log { args: log_args(editor), revs: vec![n.value.clone()], files: vec![] }),
            "unstaged" => show(Page::Diff { range: vec![], args: vec![], files: vec![] }),
            "staged" => show(Page::Diff { range: vec!["--cached".into()], args: vec![], files: vec![] }),
            "recent" => show(Page::Log { args: log_args(editor), revs: vec!["HEAD".into()], files: vec![] }),
            "unpushed" => show(Page::Log { args: log_args(editor), revs: vec![format!("{}..HEAD", n.value)], files: vec![] }),
            "unpulled" => show(Page::Log { args: log_args(editor), revs: vec![format!("HEAD..{}", n.value)], files: vec![] }),
            _ => return self.fold(editor, "toggle", ""),
        };
        self.show(editor, &repo, page)
    }

    /// A file as it was in `rev`, in a buffer of its own that cannot be edited.
    fn show_blob(&mut self, editor: &mut Editor, repo: &Path, rev: &str, file: &str, line: Option<usize>) -> Result<()> {
        let text = git::pages::blob(repo, rev, file)?;
        let short = |r: &str| match r.trim_end_matches('^') {
            hash if hash.len() == 40 => format!("{}{}", &hash[..8], &r[40..]),
            _ => r.to_string(),
        };
        let name = Path::new(file).file_name().map_or(file.into(), |n| n.to_string_lossy().into_owned());
        let language = zemacs_syntax::language_for_path(Path::new(file));
        // Stepping from one version to another takes its place, and `q` goes
        // back to what the first of them was opened from.
        let old = editor.buffer.id;
        let stepped = editor.buffer.sections.as_ref().is_some_and(|s| s.view == "blob");
        let from = self.blob_from(old).unwrap_or(old);
        editor.show_text(&format!("{name}~{}~", short(rev)), &text, language.clone());
        editor.buffer.major_mode = zemacs_core::major_mode_for(language.as_deref());
        editor.buffer.sections = Some(Arc::new(zemacs_core::Sections {
            root: repo.to_path_buf(),
            view: "blob".into(),
            of: format!("{rev}:{file}"),
            ..Default::default()
        }));
        editor.apply(EditorCommand::SetMinorMode("magit-blob-mode".into(), true));
        self.blobs.push((editor.buffer.id, from));
        if stepped && old != editor.buffer.id {
            close(editor, old);
        }
        if let Some(line) = line {
            crate::files::goto_hit_line(editor, line);
        }
        editor.apply(EditorCommand::Status(String::new()));
        Ok(())
    }

    /// Where the old version of a file in `blob` was opened from. Forgotten by
    /// being asked: whoever asks is about to leave it.
    fn blob_from(&mut self, blob: BufferId) -> Option<BufferId> {
        let at = self.blobs.iter().position(|b| b.0 == blob)?;
        Some(self.blobs.swap_remove(at).1)
    }

    // ------------------------------------------------- what has been run

    fn show_processes(&mut self, editor: &mut Editor, repo: &Path) -> Result<()> {
        let i = self.place(editor, repo, None);
        self.draw_processes(editor, i);
        // The last one is the one that brought anybody here.
        let last = self.views[i].tree.children(None).last();
        if let Some(row) = last.and_then(|n| self.views[i].row_of(n)) {
            editor.buffer.cursor = editor.buffer.row_start(row);
            editor.ensure_cursor_visible();
        }
        Ok(())
    }

    fn draw_processes(&mut self, editor: &mut Editor, i: usize) {
        let v = &mut self.views[i];
        let mut tree = Tree::default();
        let mine: Vec<&Ran> = self.log.iter().filter(|(r, _)| *r == v.repo).map(|(_, ran)| ran).collect();
        let many = mine.len();
        for (n, ran) in mine.into_iter().enumerate() {
            let code = match ran.code {
                Some(0) => cell("  0 ", Face::Dim),
                Some(c) => cell(format!("{c:>3} "), Face::Error),
                None => cell("  - ", Face::Error),
            };
            let rows: Vec<Vec<git::Cell>> = ran.out.lines().map(|l| vec![cell(l.rsplit('\r').next().unwrap_or(l), Face::Plain)]).collect();
            tree.add(None, Node {
                kind: "process",
                value: n.to_string(),
                head: vec![code, cell(&ran.shown, Face::Heading), cell(format!("  {:.2}s", ran.took.as_secs_f32()), Face::Dim)],
                body: if rows.is_empty() { Body::None } else { Body::Rows(rows) },
                open: n + 1 == many || !ran.ok(),
                ..Default::default()
            });
        }
        for job in self.jobs.iter().filter(|j| j.repo == v.repo) {
            let head = vec![cell("run ", Face::Warn), cell(&job.shown, Face::Heading), cell("  x stops it", Face::Dim)];
            tree.add(None, Node { kind: "process", value: format!("job {}", job.id), head, ..Default::default() });
        }
        if tree.nodes.is_empty() {
            tree.add(None, Node { kind: "note", head: vec![cell("magit has run nothing here yet", Face::Dim)], ..Default::default() });
        }
        v.adopt(tree);
        v.shown = 1;
        v.asked = 1;
        v.draw(editor, PageCursor::Keep);
    }
}

/// Kill a buffer by its id.
fn close(editor: &mut Editor, id: BufferId) {
    if let Some(at) = editor.buffer_ids().iter().position(|&b| b == id) {
        editor.apply(EditorCommand::KillBuffer(at));
    }
}

/// The level after the one these sections show now: headings, what is in them,
/// everything, and round again.
fn next_level(v: &View, tops: &[usize]) -> usize {
    let open = |n: usize| v.tree.is_open(n, &v.open) && v.tree.can_open(n);
    let inside = |&n: &usize| v.tree.children(Some(n)).any(open);
    match (tops.iter().any(|&n| open(n)), tops.iter().any(inside)) {
        (false, _) => 2,
        (true, false) if tops.iter().any(|n| v.tree.children(Some(*n)).any(|c| v.tree.can_open(c) && v.tree.nodes[c].body != Body::Later)) => 4,
        _ => 1,
    }
}

/// What a log opened with `RET` is shown with: what `l` would show it with.
fn log_args(editor: &Editor) -> Vec<String> {
    let mut args = editor.transients.args_of("magit-log");
    args.retain(|a| !a.starts_with("file:"));
    if args.is_empty() {
        args = vec!["--graph".into(), format!("-n{LOG}")];
    }
    args
}

/// The number of line `at` of a hunk in the file, and whether it is a line that
/// is no longer there.
fn line_in(hunk: &str, at: usize) -> (usize, bool) {
    let header = hunk.lines().next().unwrap_or("");
    let start = |sign: char| {
        let from = header.find(sign).map_or("", |i| &header[i + 1..]);
        from.split([',', ' ']).next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(1)
    };
    let body: Vec<&str> = hunk.lines().skip(1).collect();
    // The heading stands for the first thing that changed under it.
    let at = if at == 0 { body.iter().position(|l| l.starts_with(['+', '-'])).map_or(1, |i| i + 1) } else { at };
    let gone = body.get(at - 1).is_some_and(|l| l.starts_with('-'));
    let (sign, other) = if gone { ('-', '+') } else { ('+', '-') };
    let before = body[..(at - 1).min(body.len())].iter().filter(|l| !l.starts_with([other, '\\'])).count();
    ((start(sign) + before).max(1), gone)
}

/// `path` as git names it: relative to the root of the repository.
fn within(repo: &Path, path: &str) -> String {
    let p = Path::new(path);
    let inside = p.strip_prefix(repo).ok().map(Path::to_path_buf).or_else(|| {
        // `/tmp/x` is `/private/tmp/x`, which is the name git gives the root.
        let real = p.is_absolute().then(|| p.canonicalize().ok()).flatten()?;
        real.strip_prefix(repo.canonicalize().ok()?).ok().map(Path::to_path_buf)
    });
    inside.map_or(path.to_string(), |p| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests;

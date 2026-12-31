//! Running a git command for its effect: what was said, how it ended, and the
//! editor it asks for, which is this one.
//!
//! **git wants an editor for a message and for a rebase's list**, and takes the
//! name of a program that returns when the file is written. The usual ways round
//! that are to work out the message here and pass it in (`-F -`), which loses
//! everything git puts in the template, `commit.verbose` and the hooks that
//! write there, or never to use the commands that ask. Instead the program is
//! real, and is four lines of `sh`: it says which file it was given and waits to
//! be told that the file is ready. Commit, amend, squash, `rebase -i`, `tag -a`
//! and a merge that stops for its message are then all the plain git command,
//! with every switch it has.

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

/// How long after git has ended to go on reading what it said.
const LINGER: Duration = Duration::from_millis(300);

/// One thing to do. A command is often two or three of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Git { argv: Vec<String>, stdin: Option<String> },
    /// Files moved to the system's trash: what "delete" means for a file nobody
    /// else has a copy of.
    Trash(Vec<PathBuf>),
}

impl Step {
    pub fn git<S: Into<String>>(argv: impl IntoIterator<Item = S>) -> Step {
        Step::Git { argv: argv.into_iter().map(Into::into).collect(), stdin: None }
    }

    /// A patch to `git apply`, with these flags.
    pub fn apply(flags: &[&str], patch: String) -> Step {
        let mut argv = vec!["apply".to_string()];
        argv.extend(flags.iter().map(|f| f.to_string()));
        // A tab-versus-space quibble must not stop a hunk the user can see from
        // being staged; `-` is the patch on stdin, so there is no file to leak.
        argv.extend(["--whitespace=nowarn".into(), "-".into()]);
        Step::Git { argv, stdin: Some(patch) }
    }

    /// Whether another machine has a say in how long it takes, which nobody
    /// should wait for with their hands on the keys.
    pub fn is_far(&self) -> bool {
        const FAR: [&str; 7] = ["push", "pull", "fetch", "clone", "submodule", "remote", "ls-remote"];
        matches!(self, Step::Git { argv, .. } if argv.iter().any(|a| FAR.contains(&a.as_str())))
    }

    /// As it would be typed, for the process buffer.
    pub fn shown(&self) -> String {
        match self {
            Step::Git { argv, .. } => {
                let quote = |a: &String| match a.chars().all(|c| c.is_ascii_alphanumeric() || "-_=./:@{}~^+,%".contains(c)) && !a.is_empty() {
                    true => a.clone(),
                    false => format!("'{}'", a.replace('\'', r"'\''")),
                };
                format!("git {}", argv.iter().map(quote).collect::<Vec<_>>().join(" "))
            }
            Step::Trash(paths) => {
                let names: Vec<_> = paths.iter().map(|p| p.to_string_lossy()).collect();
                format!("trash {}", names.join(" "))
            }
        }
    }
}

/// How one step went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ran {
    pub shown: String,
    /// What git said, both streams as they came.
    pub out: String,
    /// `None` when it could not be run or was killed.
    pub code: Option<i32>,
    pub took: Duration,
}

impl Ran {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }

    /// The line worth putting in the echo area: git's own complaint when it
    /// failed, its last word when it did not.
    pub fn say(&self) -> String {
        // A carriage return is progress drawn over itself: only what came after
        // the last one is still there to be read.
        let lines: Vec<&str> = self.out.lines().map(|l| l.rsplit('\r').next().unwrap_or(l).trim()).filter(|l| !l.is_empty()).collect();
        let loud = ["fatal:", "error:", "CONFLICT", "! [", "hint: Resolve"];
        let found = match self.ok() {
            true if lines.first().is_some_and(|l| l.starts_with('[')) => lines.first(), // [main 1a2b3c] subject
            true => lines.iter().rev().find(|l| !l.starts_with("hint:")),
            false => lines.iter().find(|l| loud.iter().any(|w| l.contains(w))).or(lines.first()),
        };
        found.map(|l| l.to_string()).unwrap_or_default()
    }
}

/// Where git's request for an editor is left and answered. A directory of its
/// own per command, gone with the command.
#[derive(Debug)]
pub struct Desk(PathBuf);

/// The "editor". It is handed the file last, whatever flags come before it.
/// `kill -0` is what lets it go when the process that would answer has died:
/// git, and the lock it holds, must not outlive the editor waiting for a key.
const EDITOR: &str = r#"for f; do :; done
case $f in /*) ;; *) f=$PWD/$f ;; esac
printf %s "$f" > "$ZEMACS_DESK/ask.part" && mv "$ZEMACS_DESK/ask.part" "$ZEMACS_DESK/ask"
until [ -e "$ZEMACS_DESK/answer" ]; do kill -0 "$ZEMACS_PID" 2>/dev/null || exit 1; sleep 0.03; done
read -r code < "$ZEMACS_DESK/answer"; rm -f "$ZEMACS_DESK/answer"; exit "$code"
"#;

impl Desk {
    pub fn new() -> Result<Desk> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("zemacs-git-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(name);
        // Nobody else's business: what is asked for here is run by git.
        let mut make = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(&dir).with_context(|| format!("making {}", dir.display()))?;
        std::fs::write(dir.join("editor"), EDITOR)?;
        Ok(Desk(dir))
    }

    /// The file git wants written, once.
    fn asked(&self) -> Option<PathBuf> {
        let ask = self.0.join("ask");
        let path = std::fs::read(&ask).ok()?;
        let _ = std::fs::remove_file(&ask);
        Some(crate::to_path(&path))
    }

    /// Tell git the file is ready, or that nobody is going to write it.
    pub fn answer(&self, ready: bool) -> Result<()> {
        let part = self.0.join("answer.part");
        std::fs::write(&part, if ready { "0\n" } else { "1\n" })?;
        std::fs::rename(part, self.0.join("answer")).context("answering git")
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run `step`. `asked` is called with each file git wants edited, and the answer
/// goes to the desk whenever it comes; `pid` holds the child while it lives.
pub fn step(repo: &Path, step: &Step, desk: Option<&Arc<Desk>>, pid: &AtomicU32, mut asked: impl FnMut(PathBuf)) -> Ran {
    let begun = Instant::now();
    let mut ran = Ran { shown: step.shown(), ..Default::default() };
    let done = match step {
        Step::Trash(paths) => trash(repo, paths).map(|()| Some(0)),
        Step::Git { argv, stdin } => run(repo, argv, stdin.as_deref(), desk, pid, &mut ran.out, &mut asked),
    };
    match done {
        Ok(code) => ran.code = code,
        Err(e) => ran.out.push_str(&format!("error: {e:#}\n")),
    }
    ran.took = begun.elapsed();
    ran
}

fn run(
    repo: &Path,
    argv: &[String],
    stdin: Option<&str>,
    desk: Option<&Arc<Desk>>,
    pid: &AtomicU32,
    out: &mut String,
    asked: &mut impl FnMut(PathBuf),
) -> Result<Option<i32>> {
    let mine = std::process::id().to_string();
    // A command that names its own editor (`-c sequence.editor=true`, for a
    // rebase that is to take git's list as it is) means it; the variables would
    // outrank it.
    let own = |key: &str| argv.iter().find_map(|a| a.strip_prefix(key)).map(OsStr::new);
    let editor = r#"sh "$ZEMACS_DESK/editor""#;
    let mut env: Vec<(&str, &OsStr)> = vec![("GIT_TERMINAL_PROMPT", "0".as_ref())];
    match desk {
        Some(d) => {
            env.extend([("ZEMACS_DESK", d.0.as_os_str()), ("ZEMACS_PID", mine.as_ref())]);
            env.push(("GIT_EDITOR", own("core.editor=").unwrap_or(editor.as_ref())));
            env.push(("GIT_SEQUENCE_EDITOR", own("sequence.editor=").unwrap_or(editor.as_ref())));
        }
        None => env.push(("GIT_EDITOR", "true".as_ref())),
    }
    let args: Vec<std::ffi::OsString> = argv.iter().map(Into::into).collect();
    let mut command: Command = crate::command(repo, &args, &env);
    let (mut from, to) = std::io::pipe()?;
    command.stdout(to.try_clone()?).stderr(to);
    command.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() });
    let mut child = command.spawn().context("running git")?;
    // The command holds the pipe's other end, and while it does nobody reads an
    // end of file.
    drop(command);
    pid.store(child.id(), Ordering::Relaxed);
    let input = child.stdin.take().zip(stdin.map(str::to_string));
    let writer = input.map(|(mut pipe, text)| std::thread::spawn(move || drop(pipe.write_all(text.as_bytes()))));
    let said = Arc::new(Mutex::new(Vec::new()));
    let (ended, end) = std::sync::mpsc::channel::<()>();
    let all = said.clone();
    std::thread::spawn(move || {
        let mut some = [0; 8192];
        while let Ok(n @ 1..) = from.read(&mut some) {
            all.lock().unwrap().extend_from_slice(&some[..n]);
        }
        drop(ended);
    });
    let status = match desk {
        None => child.wait(),
        Some(d) => {
            let begun = Instant::now();
            loop {
                if let Some(path) = d.asked() {
                    asked(path);
                }
                match child.try_wait() {
                    Ok(None) => {}
                    other => break other.map(|s| s.expect("just matched")),
                }
                // Quick while a hook or a merge may still finish at once, and
                // slow when a message is being written.
                std::thread::sleep(Duration::from_millis(if begun.elapsed().as_secs() < 2 { 4 } else { 40 }));
            }
        }
    };
    pid.store(0, Ordering::Relaxed);
    if let Some(w) = writer {
        let _ = w.join();
    }
    // Its output ends when everything it started has let go of it, and that may
    // be never: ssh stays behind when `ControlPersist` says so, and a hook
    // outlives a push that was stopped. git is done when git is.
    let _ = end.recv_timeout(LINGER);
    *out = String::from_utf8_lossy(&said.lock().unwrap()).into_owned();
    Ok(status?.code())
}

/// Move files to the trash, under a name nothing there has yet.
fn trash(repo: &Path, paths: &[PathBuf]) -> Result<()> {
    let far = zemacs_tramp::parse(&repo.to_string_lossy()).is_some();
    if far || !cfg!(target_os = "macos") {
        // There is no trash on the other end of an ssh connection.
        let mut argv = vec!["clean".to_string(), "-fdq".into(), "--".into()];
        argv.extend(paths.iter().map(|p| p.to_string_lossy().into_owned()));
        crate::git(repo, argv)?;
        return Ok(());
    }
    let home = std::env::var_os("HOME").context("no $HOME, so no trash")?;
    let bin = PathBuf::from(home).join(".Trash");
    std::fs::create_dir_all(&bin)?;
    for path in paths {
        let from = repo.join(path);
        let name = from.file_name().context("no such file")?.to_string_lossy().into_owned();
        let to = (0..)
            .map(|n| bin.join(if n == 0 { name.clone() } else { format!("{name} {n}") }))
            .find(|p| p.symlink_metadata().is_err())
            .expect("there is always another number");
        std::fs::rename(&from, &to).with_context(|| format!("moving {} to the trash", path.display()))?;
    }
    Ok(())
}

//! zemacs-git — the git half of magit.
//!
//! Three parts, deliberately kept apart:
//!
//! * **Talking to git** (this module, [`hunk`], [`gutter`], [`state`]): everything
//!   shells out to the `git` binary through [`std::process::Command`]. No
//!   libgit2 — the porcelain formats below are documented as stable, `git` is
//!   already installed on any machine that has a repository worth looking at,
//!   and a linked C library is a real build liability for an editor that mostly
//!   wants a dozen commands.
//! * **Pages** ([`pages`], [`tree`], [`diff`]): what each magit buffer shows, read
//!   whole and handed over as a tree of sections. Nothing here remembers one:
//!   what is folded belongs to the buffer, and the app keeps it.
//! * **Doing things** ([`exec`], [`danger`]): a command is git's own arguments, in
//!   the order they are typed. There is no function here per git verb, because
//!   each would be a place to forget a switch; which command to run is Lisp's
//!   business (`runtime/modes/magit-commands.lisp`), and whether it can lose work
//!   is read off the arguments by [`danger::question`].
//!
//! Why `--porcelain=v2 -z` for status:
//!
//! * v1 is the human format with the colours turned off. It is explicitly not
//!   designed for parsing and it loses information we need: rename sources,
//!   ahead/behind counts, and whether HEAD is unborn or detached.
//! * `-z` terminates each record with NUL and, crucially, turns path quoting
//!   *off*. Without it git C-escapes and double-quotes any path holding a
//!   space, a quote or a non-ASCII byte (`"my dir \"q\"/caf\303\251.rs"`). With
//!   `-z` the bytes between two NULs simply *are* the path. The one wrinkle is
//!   that `-z` also splits a rename record's `path<TAB>origPath` pair into two
//!   NUL-separated tokens, so parsing a `2 ` record consumes the record *after*
//!   it as well.
//!
//! Nothing here goes near a shell: every argument is a separate
//! [`Command::arg`], and user-supplied paths are passed after `--`, so a file
//! called `; rm -rf ~` or `-n` is just a file. Revisions cannot be passed after
//! `--`, so they go through [`rev`] instead, which refuses anything that would
//! read as a flag. The single exception is the editor git asks for, which is a
//! shell command by construction — see [`exec`] for how that is kept safe.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use anyhow::{bail, Context, Result};

pub mod danger;
pub mod diff;
pub mod exec;
mod gutter;
mod hunk;
pub mod pages;
pub mod state;
pub mod tree;
mod under;
pub use under::{under, Under};

pub use diff::{FileDiff, Side};
pub use exec::{Desk, Ran, Step};
pub use gutter::{blame_line, branch, changes, indexed, locate, stage_change, Change, Tracked};
pub use hunk::Hunk;
pub use pages::{Loaded, Page};
pub use tree::{Band, Body, Cell, Face, Line, Node, Open, Tree};

/// What git says about the working tree and the index.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// Current branch, or `None` when HEAD is detached.
    pub branch: Option<String>,
    /// Upstream tracking branch (`origin/main`), if one is configured.
    pub upstream: Option<String>,
    /// Commits we have that the upstream does not.
    pub ahead: usize,
    /// Commits the upstream has that we do not.
    pub behind: usize,
    pub staged: Vec<FileChange>,
    /// Worktree changes, including conflicts ([`ChangeKind::Unmerged`]) —
    /// staging a conflicted file is exactly how you mark it resolved.
    pub unstaged: Vec<FileChange>,
    /// Files git has never been told about; a directory of nothing else is one
    /// entry, with a `/` at its end.
    pub untracked: Vec<PathBuf>,
    /// HEAD points at a commit rather than a branch.
    pub detached: bool,
    /// Repository has no commits yet, so HEAD is unborn.
    pub unborn: bool,
}

/// One changed file, on one side of the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// Path relative to the repository root.
    pub path: PathBuf,
    pub status: ChangeKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    /// Symlink became a regular file, or similar.
    TypeChanged,
    Renamed {
        from: PathBuf,
    },
    Copied {
        from: PathBuf,
    },
    /// Conflicted: the index holds stages 1/2/3 for this path.
    Unmerged,
}

/// A commit, named.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Commit {
    /// Abbreviated, as git chose to abbreviate it.
    pub hash: String,
    pub subject: String,
}

/// A local branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    /// Whether HEAD is on it.
    pub head: bool,
}

// ---------------------------------------------------------------- commands

/// The repository containing `from`, or `None` if it is not in one.
///
/// `from` may be a file; its directory is used.
pub fn repo_root(from: &Path) -> Option<PathBuf> {
    // A remote name goes as it is: asking whether it is a directory would be a
    // round trip of its own, and the far side's `cd` already falls back to the
    // parent of a file — see `zemacs_tramp::command_argv`.
    let remote = zemacs_tramp::parse(&from.to_string_lossy());
    let dir = if remote.is_some() || from.is_dir() { from } else { from.parent()? };
    let mut out = git(dir, ["rev-parse", "--show-toplevel"]).ok()?;
    // `rev-parse` prints the path raw and unquoted, so trimming the newline is
    // the whole of the parsing.
    while matches!(out.last(), Some(b'\n' | b'\r')) {
        out.pop();
    }
    if out.is_empty() {
        return None;
    }
    // ...and a remote top-level is a path *there*, so it goes back into a name
    // on that host: everything downstream joins files onto it and opens them.
    Some(match remote {
        Some(there) => {
            let path = String::from_utf8_lossy(&out).into_owned();
            PathBuf::from(zemacs_tramp::RemotePath { path, ..there }.to_string())
        }
        None => to_path(&out),
    })
}

/// Everything in the working tree and index. Errors if `repo` is not a
/// repository, rather than reporting a clean tree.
pub fn status(repo: &Path) -> Result<Status> {
    Ok(parse(&git(repo, ["status", "--porcelain=v2", "--branch", "-z"])?))
}

/// The local branches, in git's order, with HEAD's marked.
pub fn branches(repo: &Path) -> Result<Vec<Branch>> {
    // A branch name can hold neither a space nor a newline, so the plainest
    // possible format is already unambiguous: `<name> *` for HEAD's.
    let out = git(
        repo,
        [
            "for-each-ref",
            "--format=%(refname:short) %(HEAD)",
            "refs/heads/",
        ],
    )?;
    Ok(String::from_utf8_lossy(&out)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let name = fields.next()?;
            Some(Branch {
                name: name.to_string(),
                head: fields.next() == Some("*"),
            })
        })
        .collect())
}

/// Every name a revision prompt should offer: local branches, then
/// remote-tracking branches, then tags, each group in git's own order.
/// `origin/HEAD` is left out — it names a branch that is already in the list.
pub fn refs(repo: &Path) -> Result<Vec<String>> {
    let out = git(
        repo,
        [
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads/",
            "refs/remotes/",
            "refs/tags/",
        ],
    )?;
    Ok(String::from_utf8_lossy(&out)
        .lines()
        .filter_map(|r| {
            r.strip_prefix("refs/heads/")
                .or_else(|| r.strip_prefix("refs/remotes/"))
                .or_else(|| r.strip_prefix("refs/tags/"))
        })
        .filter(|name| !name.ends_with("/HEAD"))
        .map(str::to_string)
        .collect())
}

// ------------------------------------------------------------ running git

/// Run git in `repo`, with extra environment and optional stdin, erroring with
/// git's own stderr when it fails.
pub(crate) fn run_with<I, S>(
    repo: &Path,
    args: I,
    env: &[(&str, &OsStr)],
    stdin: Option<&str>,
) -> Result<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let args: Vec<OsString> = args
        .into_iter()
        .map(|a| a.as_ref().to_os_string())
        .collect();
    let out = run_any(repo, &args, env, stdin)?;
    if !out.status.success() {
        let mut msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if msg.is_empty() {
            msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
        }
        bail!("git {} failed: {msg}", pretty(&args));
    }
    Ok(out)
}

/// [`run_with`] without its opinion of the exit status, for the one command
/// whose status is an answer: `git diff --no-index` exits 1 to say "they differ".
pub(crate) fn run_any(
    repo: &Path,
    args: &[OsString],
    env: &[(&str, &OsStr)],
    stdin: Option<&str>,
) -> Result<Output> {
    // An editor must never be blocked by a child process waiting on a
    // terminal it does not have: no credential prompt on push, no editor
    // spawned for a merge commit message. `GIT_OPTIONAL_LOCKS` lets a status
    // refresh coexist with a `git` the user is running in a terminal, instead
    // of fighting over index.lock.
    let base: [(&str, &OsStr); 3] = [
        ("GIT_TERMINAL_PROMPT", OsStr::new("0")),
        ("GIT_EDITOR", OsStr::new("true")),
        ("GIT_OPTIONAL_LOCKS", OsStr::new("0")),
    ];
    let all: Vec<(&str, &OsStr)> = base.iter().chain(env).copied().collect();
    let mut command = command(repo, args, &all);

    match stdin {
        None => command.output(),
        Some(input) => {
            // `output()` cannot both write and read, so the pipe is wired by
            // hand. stdout and stderr are still pipes, so a patch big enough to
            // fill git's own output buffer cannot deadlock us.
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = command
                .spawn()
                .with_context(|| format!("running `git {}`", pretty(args)))?;
            {
                use std::io::Write;
                let mut pipe = child.stdin.take().context("git took no stdin")?;
                pipe.write_all(input.as_bytes())
                    .with_context(|| format!("feeding `git {}`", pretty(args)))?;
            }
            child.wait_with_output()
        }
    }
    .with_context(|| format!("running `git {}`", pretty(args)))
}

/// `git ARGS` in `repo`, here or over there, with `env` set and nothing run yet.
///
/// The one seam every git call goes through, so a repository on another machine
/// is the same code with a different child: `ssh`, running exactly this `git`
/// and these arguments in the repository there, each word quoted by tramp and
/// the environment carried as `env` words rather than set on the local client.
/// stdin and stdout pass through ssh unchanged, which is all a patch or a
/// porcelain parse needs.
pub(crate) fn command(repo: &Path, args: &[OsString], env: &[(&str, &OsStr)]) -> Command {
    // File names as they are, and not with their accents spelled in octal.
    let plain = ["-c", "core.quotePath=false"];
    match zemacs_tramp::parse(&repo.to_string_lossy()) {
        Some(there) => {
            let text = |s: &OsStr| s.to_string_lossy().into_owned();
            let argv: Vec<String> = std::iter::once("git")
                .chain(plain)
                .map(str::to_string)
                .chain(args.iter().map(|a| text(a)))
                .collect();
            let env: Vec<(String, String)> = env.iter().map(|(k, v)| (k.to_string(), text(v))).collect();
            let mut c = Command::new(zemacs_tramp::program());
            c.args(zemacs_tramp::command_argv(&there, &argv, &env, false));
            c
        }
        None => {
            let mut c = Command::new(program());
            c.current_dir(repo).args(plain).args(args).envs(env.iter().copied());
            c
        }
    }
}

/// The `git` to start: the one on `$PATH`.
///
/// Except that on a Mac that one is usually not git. `/usr/bin/git` is a shim
/// that asks which developer tools are selected and then runs theirs, and asking
/// takes longer than most of what we want git for: 14 ms a call against 7,
/// measured, with a dozen calls in a status. So it is asked once.
fn program() -> &'static Path {
    static GIT: OnceLock<PathBuf> = OnceLock::new();
    GIT.get_or_init(|| {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let first = std::env::split_paths(&path).map(|d| d.join("git")).find(|p| p.is_file());
        let shim = first.and_then(|p| p.canonicalize().ok()).is_some_and(|p| p == Path::new("/usr/bin/git"));
        if !(shim && cfg!(target_os = "macos")) {
            return "git".into();
        }
        let out = Command::new("git").arg("--exec-path").stdin(Stdio::null()).output();
        let real = out.ok().map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()).join("git"));
        real.filter(|p| p.is_file()).unwrap_or_else(|| "git".into())
    })
}

fn run<I, S>(repo: &Path, args: I) -> Result<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    run_with(repo, args, &[], None)
}

/// Run git to read something, and answer what it printed.
pub fn git<I, S>(repo: &Path, args: I) -> Result<Vec<u8>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    Ok(run(repo, args)?.stdout)
}

/// Refuse a revision that git would read as an option.
///
/// Paths get `--`, but revisions cannot: `git branch -- -f` is not a thing. A
/// ref name legally cannot begin with a dash anyway, so anything that does is a
/// mistake or an attack and either way is not a revision.
pub(crate) fn rev(revision: &str) -> Result<&str> {
    if revision.is_empty() || revision.starts_with('-') {
        bail!("{revision:?} is not a revision");
    }
    Ok(revision)
}

/// One commit's hash and subject.
pub(crate) fn commit_of(repo: &Path, revision: &str) -> Result<Commit> {
    let out = git(
        repo,
        [
            "show".to_string(),
            "-s".into(),
            "-z".into(),
            "--no-color".into(),
            "--format=%h%x1f%s".into(),
            rev(revision)?.to_string(),
        ],
    )?;
    records(&out)
        .into_iter()
        .next()
        .map(|(hash, subject)| Commit { hash, subject })
        .with_context(|| format!("no commit {revision}"))
}

/// Split `--format=…%x1f…` output run under `-z`: NUL between records, unit
/// separator between the two fields. Chosen over newlines because a commit
/// subject is arbitrary text and these two bytes are the ones it cannot hold.
pub(crate) fn records(out: &[u8]) -> Vec<(String, String)> {
    out.split(|&b| b == 0)
        .filter(|rec| !rec.is_empty())
        .filter_map(|rec| {
            let text = String::from_utf8_lossy(rec);
            let (head, rest) = text.split_once('\u{1f}')?;
            Some((head.to_string(), rest.to_string()))
        })
        .collect()
}

fn pretty(args: &[OsString]) -> String {
    args.iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Git records paths as bytes, and on unix a path is bytes — going through
/// `String` would mangle any filename that is not valid UTF-8.
#[cfg(unix)]
pub(crate) fn to_path(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
pub(crate) fn to_path(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// The `.git` directory, which is where every trace of a half-finished
/// operation lives. Not always `repo/.git`: a worktree's is elsewhere.
///
/// Refused for a remote repository. Every caller reads or *writes* files in it
/// with `std::fs` — the rebase todo is written there — and a path on the host
/// handed to this machine's filesystem is at best a miss and at worst a write
/// into a local repository that happens to live at the same path. So over ssh
/// the status shows no merge or rebase in flight, and the interactive rebase
/// says it is local only.
///
/// ponytail: the upgrade is `tramp::read`/`write` behind these, for the half
/// dozen marker files and the one todo list.
pub(crate) fn git_dir(repo: &Path) -> Result<PathBuf> {
    if zemacs_tramp::parse(&repo.to_string_lossy()).is_some() {
        bail!("rebasing and in-progress operations are local only — not over ssh");
    }
    let mut out = git(repo, ["rev-parse", "--absolute-git-dir"])?;
    while matches!(out.last(), Some(b'\n' | b'\r')) {
        out.pop();
    }
    Ok(to_path(&out))
}

// ------------------------------------------------------------ the parser

/// Parse `git status --porcelain=v2 --branch -z`.
///
/// Records are NUL-terminated. The leading byte selects the shape:
///
/// ```text
/// # branch.oid <sha>|(initial)
/// # branch.head <branch>|(detached)
/// # branch.upstream <branch>            (only when one is configured)
/// # branch.ab +<ahead> -<behind>        (only when one is configured)
/// 1 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <path>
/// 2 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <X><score> <path>\0<origPath>
/// u <XY> <sub> <m1> <m2> <m3> <mW> <h1> <h2> <h3> <path>
/// ? <path>
/// ```
///
/// `XY` is index status then worktree status, `.` meaning unchanged — which is
/// what puts one file into `staged`, `unstaged`, or both at once.
///
/// Only the final field can contain spaces, so a bounded `splitn` peels the
/// fixed columns off and leaves the path whole. Note the `2 ` record: under
/// `-z` its original path is the *next* NUL-terminated token, not a tab-joined
/// suffix, so the iterator is advanced by hand.
fn parse(out: &[u8]) -> Status {
    let mut status = Status::default();
    let mut records = out.split(|&b| b == 0);

    while let Some(rec) = records.next() {
        if rec.is_empty() {
            continue;
        }
        match rec[0] {
            b'#' => header(rec, &mut status),
            b'1' => {
                let f: Vec<&[u8]> = rec.splitn(9, |&b| b == b' ').collect();
                if f.len() < 9 {
                    continue;
                }
                push_change(&mut status, f[1], to_path(f[8]), None);
            }
            b'2' => {
                // Consumed before any early exit, or the iterator desynchronises
                // and the original path is read as the next record.
                let orig = records.next().map(to_path);
                let f: Vec<&[u8]> = rec.splitn(10, |&b| b == b' ').collect();
                if f.len() < 10 {
                    continue;
                }
                push_change(&mut status, f[1], to_path(f[9]), orig.as_deref());
            }
            b'u' => {
                let f: Vec<&[u8]> = rec.splitn(11, |&b| b == b' ').collect();
                if f.len() < 11 {
                    continue;
                }
                status.unstaged.push(FileChange {
                    path: to_path(f[10]),
                    status: ChangeKind::Unmerged,
                });
            }
            b'?' if rec.len() > 2 => status.untracked.push(to_path(&rec[2..])),
            // `!` ignored entries (never requested) and anything a future git
            // adds: skipping beats failing the whole status.
            _ => {}
        }
    }
    status
}

fn push_change(status: &mut Status, xy: &[u8], path: PathBuf, orig: Option<&Path>) {
    let (x, y) = (
        xy.first().copied().unwrap_or(b'.'),
        xy.get(1).copied().unwrap_or(b'.'),
    );
    if let Some(kind) = kind(x, orig) {
        status.staged.push(FileChange {
            path: path.clone(),
            status: kind,
        });
    }
    if let Some(kind) = kind(y, orig) {
        status.unstaged.push(FileChange { path, status: kind });
    }
}

fn kind(c: u8, from: Option<&Path>) -> Option<ChangeKind> {
    Some(match c {
        b'A' => ChangeKind::Added,
        b'M' => ChangeKind::Modified,
        b'D' => ChangeKind::Deleted,
        b'T' => ChangeKind::TypeChanged,
        // A rename with no source cannot come out of v2; drop it rather than
        // invent a path that would then be staged.
        b'R' => ChangeKind::Renamed {
            from: from?.to_path_buf(),
        },
        b'C' => ChangeKind::Copied {
            from: from?.to_path_buf(),
        },
        b'U' => ChangeKind::Unmerged,
        // `.` unchanged on this side, or a code we do not know.
        _ => return None,
    })
}

fn header(rec: &[u8], status: &mut Status) {
    // Branch names are bytes too, but they land in a `String`, so lossy is
    // forced here; it only ever affects display.
    let rec = String::from_utf8_lossy(rec);
    if let Some(v) = rec.strip_prefix("# branch.oid ") {
        status.unborn = v == "(initial)";
    } else if let Some(v) = rec.strip_prefix("# branch.head ") {
        if v == "(detached)" {
            status.detached = true;
        } else {
            status.branch = Some(v.to_string());
        }
    } else if let Some(v) = rec.strip_prefix("# branch.upstream ") {
        status.upstream = Some(v.to_string());
    } else if let Some(v) = rec.strip_prefix("# branch.ab ") {
        for token in v.split_whitespace() {
            if let Some(n) = token.strip_prefix('+') {
                status.ahead = n.parse().unwrap_or(0);
            } else if let Some(n) = token.strip_prefix('-') {
                status.behind = n.parse().unwrap_or(0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parsing is pure, so the awkward records are worth pinning down here
    /// without a repository; the integration tests drive the real thing.
    #[test]
    fn parses_z_records() {
        let out = b"# branch.oid abc123\0# branch.head main\0# branch.upstream origin/main\0\
# branch.ab +2 -3\0\
1 .M N... 100644 100644 100644 aaa bbb my dir \"q\"/caf\xc3\xa9.rs\0\
2 R. N... 100644 100644 100644 ccc ddd R100 new name.txt\0old name.txt\0\
? untracked file.txt\0";
        let s = parse(out);
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.ahead, s.behind), (2, 3));
        assert!(!s.unborn && !s.detached);
        assert_eq!(s.unstaged[0].path, PathBuf::from("my dir \"q\"/café.rs"));
        assert_eq!(s.unstaged[0].status, ChangeKind::Modified);
        assert_eq!(s.staged[0].path, PathBuf::from("new name.txt"));
        assert_eq!(
            s.staged[0].status,
            ChangeKind::Renamed {
                from: PathBuf::from("old name.txt")
            }
        );
        assert_eq!(s.untracked, vec![PathBuf::from("untracked file.txt")]);
    }

    #[test]
    fn parses_unborn_and_detached() {
        let s = parse(b"# branch.oid (initial)\0# branch.head main\0");
        assert!(s.unborn);
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!((s.ahead, s.behind), (0, 0));

        let s = parse(b"# branch.oid abc\0# branch.head (detached)\0");
        assert!(s.detached);
        assert_eq!(s.branch, None);
    }

    /// A file changed on both sides shows up twice, once per bucket.
    #[test]
    fn splits_index_and_worktree() {
        let s = parse(b"1 MM N... 100644 100644 100644 aaa bbb both.rs\0");
        assert_eq!(s.staged[0].status, ChangeKind::Modified);
        assert_eq!(s.unstaged[0].status, ChangeKind::Modified);
    }

    /// A revision is the one argument that cannot hide behind `--`.
    #[test]
    fn a_revision_that_looks_like_a_flag_is_refused() {
        assert!(rev("--hard").is_err());
        assert!(rev("-f").is_err());
        assert!(rev("").is_err());
        assert!(rev("stash@{0}").is_ok());
        assert!(rev("origin/main").is_ok());
    }

    #[test]
    fn records_split_on_the_two_bytes_a_subject_cannot_hold() {
        let out = b"abc123\x1ffirst subject\0def456\x1fa \"quoted\" one\0";
        assert_eq!(
            records(out),
            vec![
                ("abc123".to_string(), "first subject".to_string()),
                ("def456".to_string(), "a \"quoted\" one".to_string()),
            ]
        );
        // A record with no separator is dropped rather than half-read.
        assert!(records(b"nonsense\0").is_empty());
    }
}

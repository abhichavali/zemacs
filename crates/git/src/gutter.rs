//! One file's unsaved text against the index: what the marks beside its lines
//! say, staging one of them, and who last touched a line.
//!
//! The status buffer's diffs ([`crate::hunk`]) compare the *working tree* with
//! the index, which is a file on disk. These compare the text in the editor,
//! which may not have been saved, so git is handed it on stdin. git still does
//! the diffing: the user's `diff.algorithm` is honoured, and a hand-written
//! diff would be a second opinion about what changed.
//!
//! Everything here is quiet about a file it has nothing to say about, untracked,
//! ignored, conflicted or not text: `None`, never an error to show somebody who
//! only opened a file. [`stage_change`] is the exception, because it was asked.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{bail, Context, Result};

use crate::hunk::{header, send};
use crate::{git, run_any, run_with, to_path};

/// Unchanged lines put on each side of a staged change, git's own number. They
/// are what lets `git apply` notice that the index is no longer the text the
/// patch was made from.
const CONTEXT: usize = 3;

/// Where a file lives as git sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tracked {
    pub repo: PathBuf,
    /// Relative to `repo`.
    pub path: PathBuf,
    /// The index file, for a caller to `stat`. Not always `repo/.git/index`: a
    /// linked worktree and a submodule keep theirs elsewhere.
    pub index: PathBuf,
}

/// One run of lines that differ, zero-based and in git's lines, which end at
/// `\n` and nowhere else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The first changed line of the new text, or, when `count` is 0, the line
    /// the removed ones stood in front of.
    pub line: usize,
    pub count: usize,
    /// The same place in the index's text.
    pub old_line: usize,
    /// The lines that were there, terminators included. Empty for an addition.
    pub old: String,
}

/// The repository, name and index of `file`, or `None` outside a repository.
///
/// Symlinks are followed first: `~/.vimrc` pointing into a dotfiles repository
/// is that repository's file, while the link's own blob is the *name* it points
/// at and would mark every line. A file not written yet resolves through its
/// directory.
pub fn locate(file: &Path) -> Option<Tracked> {
    let file = file.canonicalize().ok().or_else(|| {
        Some(file.parent()?.canonicalize().ok()?.join(file.file_name()?))
    })?;
    // Asked of the filesystem before git is: most directories outside a
    // repository are answered without a process.
    file.ancestors().skip(1).find(|d| d.join(".git").exists())?;
    let dir = file.parent()?;
    let out = git(
        dir,
        ["rev-parse", "--show-toplevel", "--show-prefix", "--git-path", "index"],
    )
    .ok()?;
    let mut lines = out.split(|&b| b == b'\n').map(to_path);
    let (repo, prefix, index) = (lines.next()?, lines.next()?, lines.next()?);
    Some(Tracked {
        path: prefix.join(file.file_name()?),
        // Relative to the directory asked from, unless git made it absolute.
        index: dir.join(index),
        repo,
    })
}

/// The branch checked out where `at` is, or the start of the commit's name when
/// none is. Read from the file git keeps it in, which stands beside the index in a
/// linked worktree and a submodule as well: a process for one line of text would
/// cost more than everything else this module does for a file that has not changed.
pub fn branch(at: &Tracked) -> Option<String> {
    let head = std::fs::read_to_string(at.index.with_file_name("HEAD")).ok()?;
    let head = head.trim();
    Some(match head.strip_prefix("ref: ") {
        Some(name) => name.strip_prefix("refs/heads/").unwrap_or(name).to_string(),
        None => head.get(..7)?.to_string(),
    })
}

/// The index's text of a file, as a checkout would write it.
///
/// `--filters` and not the bare blob, so a file whose line endings git converts
/// is not marked changed on every line. `None` for a file that is not in the
/// index, is conflicted (no stage 0), or is not text.
pub fn indexed(at: &Tracked) -> Option<String> {
    let out = git(&at.repo, [OsStr::new("cat-file"), OsStr::new("--filters"), &blob(at)]).ok()?;
    String::from_utf8(out).ok().filter(|t| !t.contains('\0'))
}

/// `:0:PATH`. The stage is spelled out because `:1:x` is stage 1 of `x`, and a
/// file may well be called `1:x`.
fn blob(at: &Tracked) -> OsString {
    let mut spec = OsString::from(":0:");
    spec.push(&at.path);
    spec
}

/// What `text` changed about `base`, top to bottom.
pub fn changes(base: &str, text: &str) -> Result<Vec<Change>> {
    if base == text {
        return Ok(Vec::new());
    }
    // git takes one side on stdin and wants a name for the other.
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir();
    let name = dir.join(format!(
        "zemacs-git-{}-{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    write_private(&name, base).with_context(|| format!("writing {}", name.display()))?;
    let args: Vec<OsString> = [
        // The file is converted and stdin is not, so any conversion at all
        // makes every line differ.
        "-c",
        "core.autocrlf=false",
        "-c",
        "core.attributesFile=/dev/null",
        "diff",
        "--no-index",
        "--no-color",
        "--no-ext-diff",
        "-U0",
        "--inter-hunk-context=0",
        "--",
    ]
    .into_iter()
    .map(OsString::from)
    .chain([name.clone().into(), "-".into()])
    .collect();
    let out = run_any(&dir, &args, &[("GIT_ATTR_NOSYSTEM", OsStr::new("1"))], Some(text));
    let _ = std::fs::remove_file(&name);
    let out = out?;
    // 1 is "they differ"; anything above it is git failing.
    if out.status.code().is_none_or(|c| c > 1) {
        bail!("git diff failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }

    let base: Vec<&str> = base.split_inclusive('\n').collect();
    // Only the headers are read: they say which lines, and the lines are here.
    // A line of content starts with `+` or `-`, so `@@` is always a header.
    out.stdout
        .split(|&b| b == b'\n')
        .filter(|l| l.starts_with(b"@@"))
        .map(|l| {
            let line = String::from_utf8_lossy(l);
            let (a, b, c, d, _) = header(&line)?;
            // An empty range is numbered by the line *before* it, which counted
            // from zero is already the line after.
            let first = |at: usize, len: usize| if len == 0 { at } else { at.saturating_sub(1) };
            let old_line = first(a, b);
            Ok(Change {
                line: first(c, d),
                count: d,
                old_line,
                old: base.iter().skip(old_line).take(b).copied().collect(),
            })
        })
        .collect()
}

/// A new file only this user can read, refusing a name already taken: on a
/// system with one shared `/tmp`, both matter.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(text.as_bytes())
}

/// Put one of [`changes`]' answers in the index and nothing else, leaving the
/// working tree alone. `base` and `text` are what it was computed from.
///
/// The patch is written here rather than cut out of git's output, because
/// git's has no context (two changes a line apart must stay two) and a patch
/// without any applies wherever it is told to.
pub fn stage_change(at: &Tracked, base: &str, text: &str, change: &Change) -> Result<()> {
    let raw = git(&at.repo, [OsStr::new("cat-file"), OsStr::new("blob"), &blob(at)])?;
    // The index holds what the filters make of a file, so a patch to it is
    // written in that. Line endings are the one filter undone here.
    //
    // ponytail: any other clean/smudge filter (git-lfs, `ident`) is refused, and
    // `git add` is the way to stage such a file. The upgrade is running both
    // texts through `git hash-object --path` and patching between the results.
    let unix = match raw {
        r if r == base.as_bytes() => false,
        r if r == base.replace("\r\n", "\n").as_bytes() => true,
        _ => bail!(
            "{} goes through a git filter; stage the whole file instead",
            at.path.display()
        ),
    };

    let old: Vec<&str> = base.split_inclusive('\n').collect();
    let count = change.old.split_inclusive('\n').count();
    let (from, to) = (change.old_line, change.old_line + count);
    let (top, bottom) = (from.saturating_sub(CONTEXT), (to + CONTEXT).min(old.len()));
    let new: Vec<&str> = text.split_inclusive('\n').skip(change.line).take(change.count).collect();

    let mut body = String::new();
    let mut put = |mark: char, lines: &[&str]| {
        for line in lines {
            body.push(mark);
            match line.strip_suffix("\r\n") {
                Some(bare) if unix => {
                    body.push_str(bare);
                    body.push('\n');
                }
                _ => body.push_str(line),
            }
            if !line.ends_with('\n') {
                body.push_str("\n\\ No newline at end of file\n");
            }
        }
    };
    put(' ', &old[top..from]);
    put('-', &old[from..to]);
    put('+', &new);
    put(' ', &old[to..bottom]);

    let (was, now) = (bottom - top, bottom - top - count + new.len());
    // The same numbering of an empty range as in [`changes`]. Both sides start
    // at the same line: nothing above this change is in the patch.
    let start = |len: usize| if len == 0 { top } else { top + 1 };
    let name = |side: &str| quoted(&format!("{side}/{}", at.path.to_string_lossy()));
    let (a, b) = (name("a"), name("b"));
    let patch = format!(
        "diff --git {a} {b}\n--- {a}\n+++ {b}\n@@ -{},{was} +{},{now} @@\n{body}",
        start(was),
        start(now),
    );
    send(&at.repo, &patch, &["--cached"])
}

/// A name as a patch header spells it: C-quoted, always, so a space, a quote or
/// a tab in it cannot be read as the end of it.
fn quoted(name: &str) -> String {
    let mut out = String::from("\"");
    for c in name.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_ascii_control() => out.push_str(&format!("\\{:03o}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Who last changed zero-based `line` of `text`, as one line to read: author,
/// how long before `now` (seconds since the epoch), and the commit's subject.
/// `None` where git has nothing to blame: an untracked file, no commits yet.
pub fn blame_line(at: &Tracked, text: &str, line: usize, now: i64) -> Option<String> {
    let range = format!("{0},{0}", line + 1);
    let args = ["blame", "--porcelain", "-L", &range, "--contents", "-", "--"]
        .into_iter()
        .map(OsStr::new)
        .chain([at.path.as_os_str()]);
    let out = run_with(&at.repo, args, &[], Some(text)).ok()?;
    let out = String::from_utf8_lossy(&out.stdout);
    // The all-zero hash is git's name for a line no commit has.
    if out.starts_with("0000000000") {
        return Some("Not committed yet".into());
    }
    let field = |name: &str| out.lines().find_map(|l| l.strip_prefix(name));
    let when = field("author-time ")?.parse::<i64>().ok()?;
    Some(format!(
        "{}, {} \u{b7} {}",
        field("author ")?,
        ago(now - when),
        field("summary ").unwrap_or_default()
    ))
}

/// `git log --date=relative` in one unit, which is all a margin note wants.
pub(crate) fn ago(secs: i64) -> String {
    const UNITS: [(i64, &str); 6] = [
        (365 * 86_400, "year"),
        (30 * 86_400, "month"),
        (7 * 86_400, "week"),
        (86_400, "day"),
        (3_600, "hour"),
        (60, "minute"),
    ];
    match UNITS.into_iter().find(|(size, _)| secs >= *size) {
        Some((size, unit)) => {
            let n = secs / size;
            format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
        }
        None => "just now".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_said_in_its_largest_whole_unit() {
        assert_eq!(ago(-5), "just now", "a clock behind the commit's");
        assert_eq!(ago(59), "just now");
        assert_eq!(ago(60), "1 minute ago");
        assert_eq!(ago(3 * 86_400 + 5), "3 days ago");
        assert_eq!(ago(800 * 86_400), "2 years ago");
    }

    #[test]
    fn a_name_in_a_patch_header_is_quoted() {
        assert_eq!(quoted("a/my \"b\"\t.txt"), "\"a/my \\\"b\\\"\\011.txt\"");
    }
}

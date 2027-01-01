//! What each magit buffer shows: git asked, and the answer as a [`Tree`].
//!
//! A page is a value ([`Page`]) and reading one is one function ([`load`]) that
//! touches nothing but git, so the app can do it on a thread and do it again
//! whenever something has changed. The git calls a page needs are made at the
//! same time rather than one after another: starting the process is nearly all
//! of what each costs, and a status needs a dozen.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::diff::{self, FileDiff, Side};
use crate::state::{self, Sequence};
use crate::tree::{cell, Body, Cell, Face, Node, Tree};
use crate::{git, rev, ChangeKind, Status};

/// One page, by what it is a page of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Page {
    /// `args` are those of the diffs in it: `-U5`, `-w`.
    Status { args: Vec<String> },
    Log { args: Vec<String>, revs: Vec<String>, files: Vec<String> },
    Reflog { of: String },
    Commit { rev: String, args: Vec<String>, files: Vec<String> },
    Stash { name: String, args: Vec<String> },
    Stashes,
    /// `range` is what follows `git diff`: nothing for the unstaged changes,
    /// `--cached` for the staged ones, `main..topic`.
    Diff { range: Vec<String>, args: Vec<String>, files: Vec<String> },
    Refs,
    Cherry { upstream: String, head: String },
    /// `rev` empty is the file as it is in the working tree.
    Blame { rev: String, file: String },
}

/// A page that has been read.
#[derive(Debug, Clone, Default)]
pub struct Loaded {
    pub tree: Tree,
    /// What is under way in the repository, as the words a transient's `:when`
    /// asks about: `rebase`, `merge`.
    pub context: Vec<&'static str>,
    /// What the page turned out to be of, with a name resolved to a hash.
    pub of: String,
}

/// How many lines of diff a page opens by itself. Past it the files start
/// closed: laying out a generated file nobody will read is what makes opening a
/// commit slow.
const LARGE: usize = 4000;

/// Commits in the lists of the status buffer.
const RECENT: usize = 10;

/// The fields of a commit in a list, between unit separators.
const COMMIT: &str = "%H%x1f%h%x1f%D%x1f%an%x1f%at%x1f%s";

impl Page {
    /// The word Lisp knows this kind of page by, which is also its buffer's name.
    pub fn kind(&self) -> &'static str {
        match self {
            Page::Status { .. } => "status",
            Page::Log { .. } => "log",
            Page::Reflog { .. } => "reflog",
            Page::Commit { .. } => "revision",
            Page::Stash { .. } => "stash",
            Page::Stashes => "stashes",
            Page::Diff { .. } => "diff",
            Page::Refs => "refs",
            Page::Cherry { .. } => "cherry",
            Page::Blame { .. } => "blame",
        }
    }

    /// What it is of, in the words git was given.
    pub fn of(&self) -> String {
        match self {
            Page::Status { .. } | Page::Stashes | Page::Refs => String::new(),
            Page::Log { revs, files, .. } => join(revs, files),
            Page::Reflog { of } => of.clone(),
            Page::Commit { rev, .. } => rev.clone(),
            Page::Stash { name, .. } => name.clone(),
            Page::Diff { range, files, .. } => join(range, files),
            Page::Cherry { upstream, head } => format!("{upstream}..{head}"),
            Page::Blame { rev, file } if rev.is_empty() => file.clone(),
            Page::Blame { rev, file } => format!("{rev}:{file}"),
        }
    }

    /// The arguments it can be shown again with, changed.
    pub fn args_mut(&mut self) -> Option<&mut Vec<String>> {
        match self {
            Page::Status { args } | Page::Log { args, .. } | Page::Commit { args, .. } | Page::Stash { args, .. } | Page::Diff { args, .. } => {
                Some(args)
            }
            _ => None,
        }
    }

    pub fn args(&self) -> &[String] {
        match self {
            Page::Status { args } | Page::Log { args, .. } | Page::Commit { args, .. } | Page::Stash { args, .. } | Page::Diff { args, .. } => args,
            _ => &[],
        }
    }
}

fn join(revs: &[String], files: &[String]) -> String {
    let mut out = revs.join(" ");
    if !files.is_empty() {
        out.push_str(if out.is_empty() { "-- " } else { " -- " });
        out.push_str(&files.join(" "));
    }
    out
}

/// Read `page`.
pub fn load(repo: &Path, page: &Page) -> Result<Loaded> {
    std::thread::scope(|s| {
        let sequence = s.spawn(|| state::sequence(repo));
        let done = match page {
            Page::Status { args } => return status(repo, args, || sequence.join().ok().flatten()),
            Page::Log { args, revs, files } => log(repo, args, revs, files),
            Page::Reflog { of } => reflog(repo, of),
            Page::Commit { rev, args, files } => commit(repo, rev, args, files),
            Page::Stash { name, args } => stash(repo, name, args),
            Page::Stashes => stashes(repo).map(|nodes| {
                let mut tree = Tree::default();
                list(&mut tree, None, nodes);
                (tree, String::new())
            }),
            Page::Diff { range, args, files } => compare(repo, range, args, files),
            Page::Refs => refs(repo).map(|t| (t, String::new())),
            Page::Cherry { upstream, head } => cherry(repo, upstream, head),
            Page::Blame { rev, file } => blame(repo, rev, file),
        };
        let context = context(repo, sequence.join().ok().flatten().as_ref());
        done.map(|(tree, of)| Loaded { tree, context, of })
    })
}

/// The words that are true of `repo` now.
fn context(repo: &Path, sequence: Option<&Sequence>) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = sequence.map(|s| s.word).into_iter().collect();
    out.extend(sequence.filter(|s| s.bisect).map(|_| "bisect"));
    if zemacs_tramp::parse(&repo.to_string_lossy()).is_some() {
        out.push("remote");
    }
    out.retain(|w| !w.is_empty());
    out
}

/// What is inside a section whose [`Body`] is `Later`.
pub fn insides(repo: &Path, kind: &str, value: &str) -> Result<Tree> {
    let mut tree = Tree::default();
    match kind {
        "commit" => {
            let text = text(repo, &["show", "--format=", "-p", "-M", "--first-parent"], &[], rev(value)?)?;
            files(&mut tree, None, diff::parse(&text, Side::Settled), false);
        }
        "stash" => {
            let text = text(repo, &["stash", "show", "-p", "--include-untracked"], &[], rev(value)?)?;
            files(&mut tree, None, diff::parse(&text, Side::Settled), false);
        }
        // A directory git knows nothing in: the files it would add.
        "file" => {
            let out = git(repo, ["ls-files", "-z", "--others", "--exclude-standard", "--", value])?;
            for path in out.split(|&b| b == 0).filter(|p| !p.is_empty()).map(crate::to_path) {
                let head = vec![cell(show(&path), Face::Path)];
                tree.add(None, Node { kind: "file", value: path.to_string_lossy().into_owned(), head, path: Some(path), ..Default::default() });
            }
        }
        // What a branch has that the current one has not.
        _ => {
            let range = format!("HEAD..{}", rev(value)?);
            let nodes = commits(repo, &["-n100"], &[range])?;
            if nodes.is_empty() {
                let row = vec![cell("nothing HEAD does not have", Face::Dim)];
                tree.add(None, Node { kind: "note", head: row, ..Default::default() });
            }
            list(&mut tree, None, nodes);
        }
    }
    Ok(tree)
}

// --------------------------------------------------------------- the pieces

/// The flags that make a diff the same whatever the user's config says about
/// how one looks in a terminal.
const PLAIN: [&str; 4] = ["--no-ext-diff", "--no-color", "--src-prefix=a/", "--dst-prefix=b/"];

/// Run git and take what it says as text. `verb`'s first word is the command
/// and the diff flags go behind it where it is one that prints diffs.
fn text(repo: &Path, verb: &[&str], args: &[String], last: &str) -> Result<String> {
    let mut argv: Vec<String> = verb.iter().map(|s| s.to_string()).collect();
    if verb.iter().any(|v| matches!(*v, "diff" | "show")) {
        argv.extend(PLAIN.iter().map(|s| s.to_string()));
    }
    argv.extend(args.iter().cloned());
    if !last.is_empty() {
        argv.push(last.to_string());
    }
    Ok(String::from_utf8_lossy(&git(repo, argv)?).into_owned())
}

fn section(kind: &'static str, title: impl Into<String>, count: usize, open: bool) -> Node {
    let mut head = vec![cell(title, Face::Heading)];
    if count > 0 {
        head.push(cell(format!(" ({count})"), Face::Dim));
    }
    Node { kind, head, open, gap: true, ..Default::default() }
}

fn list(tree: &mut Tree, parent: Option<usize>, nodes: Vec<Node>) {
    for n in nodes {
        tree.add(parent, n);
    }
}

/// `+12 −3` after a file's name.
fn stat(d: &FileDiff) -> Vec<Cell> {
    if d.binary {
        return vec![cell("  binary", Face::Dim)];
    }
    let mut out = Vec::new();
    if d.added > 0 {
        out.push(cell(format!("  +{}", d.added), Face::Added));
    }
    if d.removed > 0 {
        out.push(cell(format!("{}−{}", if d.added > 0 { " " } else { "  " }, d.removed), Face::Removed));
    }
    out
}

fn file_head(what: &str, face: Face, path: &Path, from: Option<&Path>) -> Vec<Cell> {
    let mut head = vec![cell(format!("{what:<11}"), face)];
    if let Some(from) = from {
        head.push(cell(show(from), Face::Dim));
        head.push(cell(" → ", Face::Dim));
    }
    head.push(cell(show(path), Face::Path));
    head
}

fn face_of(what: &str) -> Face {
    match what {
        "new file" | "added" | "copied" => Face::Added,
        "deleted" => Face::Removed,
        "unmerged" => Face::Error,
        _ => Face::Changed,
    }
}

/// Add each file of a diff with its hunks, `open` or closed.
fn files(tree: &mut Tree, parent: Option<usize>, diffs: Vec<FileDiff>, open: bool) {
    for d in diffs {
        let head = file_head(d.what, face_of(d.what), &d.path, d.from.as_deref());
        file(tree, parent, d, head, open);
    }
}

fn file(tree: &mut Tree, parent: Option<usize>, d: FileDiff, mut head: Vec<Cell>, open: bool) {
    head.extend(stat(&d));
    let index = tree.diffs.len();
    let node = tree.add(
        parent,
        Node {
            kind: "file",
            value: d.path.to_string_lossy().into_owned(),
            head,
            open,
            path: Some(d.path.clone()),
            diff: Some(index),
            ..Default::default()
        },
    );
    for (i, h) in d.hunks.iter().enumerate() {
        let (range, context) = match h.header.rfind("@@") {
            Some(at) if at > 2 => h.header.split_at(at + 2),
            _ => (h.header.as_str(), ""),
        };
        tree.add(
            Some(node),
            Node {
                kind: "hunk",
                value: i.to_string(),
                head: vec![cell(range, Face::Hunk), cell(context, Face::Dim)],
                body: Body::Hunk(index, i),
                open: true,
                path: Some(d.path.clone()),
                ..Default::default()
            },
        );
    }
    tree.diffs.push(d);
}

fn show(path: &Path) -> String {
    path.to_string_lossy().replace(['\n', '\r'], "␊")
}

fn total(diffs: &[FileDiff]) -> (usize, usize) {
    diffs.iter().fold((0, 0), |(a, r), d| (a + d.added, r + d.removed))
}

/// `3 files changed  +10 −2`.
fn summary(diffs: &[FileDiff]) -> Vec<Cell> {
    let (a, r) = total(diffs);
    let n = diffs.len();
    vec![
        cell(format!("{n} file{} changed", if n == 1 { "" } else { "s" }), Face::Heading),
        cell(format!("  +{a}"), Face::Added),
        cell(format!(" −{r}"), Face::Removed),
    ]
}

/// The names on a commit: `HEAD -> refs/heads/main, tag: refs/tags/v1, …`, which
/// is what `%D` says when asked for whole names.
fn decorations(names: &str) -> Vec<Cell> {
    let mut out = Vec::new();
    for name in names.split(", ").filter(|n| !n.is_empty()) {
        let (name, current) = match name.strip_prefix("HEAD -> ") {
            Some(n) => (n, true),
            None => (name, false),
        };
        let (text, face) = if let Some(t) = name.strip_prefix("tag: ") {
            (t.strip_prefix("refs/tags/").unwrap_or(t), Face::Tag)
        } else if let Some(b) = name.strip_prefix("refs/heads/") {
            (b, if current { Face::Current } else { Face::Branch })
        } else if let Some(r) = name.strip_prefix("refs/remotes/") {
            if r.ends_with("/HEAD") {
                continue;
            }
            (r, Face::Remote)
        } else if name == "HEAD" {
            ("@", Face::Current)
        } else {
            continue;
        };
        out.push(cell(text, face));
        out.push(cell(" ", Face::Plain));
    }
    out
}

/// One commit of a list, from the fields of [`COMMIT`].
fn commit_node(line: &str, graph: Vec<Cell>) -> Option<Node> {
    let f: Vec<&str> = line.splitn(6, '\u{1f}').collect();
    let [hash, short, names, author, time, subject] = f[..] else { return None };
    let mut head = vec![cell(short, Face::Hash), cell(" ", Face::Plain)];
    head.extend(graph);
    head.extend(decorations(names));
    head.push(cell(subject.trim_end(), Face::Plain));
    Some(Node {
        kind: "commit",
        value: hash.to_string(),
        head,
        margin: margin(author, time),
        body: Body::Later,
        ..Default::default()
    })
}

/// The author and the age, in columns: what stands at the right of a commit.
fn margin(author: &str, time: &str) -> Vec<Cell> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let age = time.trim().parse::<i64>().map(|t| age(now - t)).unwrap_or_default();
    let name: String = match author.chars().count() {
        0..=18 => author.to_string(),
        _ => author.chars().take(17).chain(['…']).collect(),
    };
    vec![cell(format!("{name:<18} "), Face::Author), cell(format!("{age:>10}"), Face::Dim)]
}

fn age(secs: i64) -> String {
    let text = crate::gutter::ago(secs);
    text.strip_suffix(" ago").unwrap_or(&text).to_string()
}

fn commits(repo: &Path, args: &[&str], revs: &[String]) -> Result<Vec<Node>> {
    let format = format!("--format={COMMIT}");
    let mut argv = vec!["log", "--decorate=full", "--no-show-signature", &format];
    argv.extend(args);
    for r in revs {
        argv.push(rev(r)?);
    }
    argv.push("--");
    let out = String::from_utf8_lossy(&git(repo, argv)?).into_owned();
    Ok(out.lines().filter_map(|l| commit_node(l, Vec::new())).collect())
}

fn stashes(repo: &Path) -> Result<Vec<Node>> {
    let out = git(repo, ["stash", "list", "--format=%gd%x1f%gs%x1f%an%x1f%at"])?;
    let one = |line: &str| {
        let f: Vec<&str> = line.splitn(4, '\u{1f}').collect();
        let [name, message, author, time] = f[..] else { return None };
        Some(Node {
            kind: "stash",
            value: name.to_string(),
            head: vec![cell(name, Face::Hash), cell(" ", Face::Plain), cell(message, Face::Plain)],
            margin: margin(author, time),
            body: Body::Later,
            ..Default::default()
        })
    };
    Ok(String::from_utf8_lossy(&out).lines().filter_map(one).collect())
}

// --------------------------------------------------------------- the status

/// What git's config says about where branches go.
#[derive(Debug, Default)]
struct Config(Vec<(String, String)>);

impl Config {
    fn read(repo: &Path) -> Config {
        let keys = r"^(branch\..*\.(remote|merge|pushremote|rebase)|remote\.pushdefault|pull\.rebase)$";
        let out = git(repo, ["config", "-z", "--get-regexp", keys]).unwrap_or_default();
        Config(
            String::from_utf8_lossy(&out)
                .split('\0')
                .filter_map(|r| r.split_once('\n'))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// Where `branch` is pushed when that is said to be somewhere of its own.
    fn push(&self, branch: &str) -> Option<String> {
        let remote = self.get(&format!("branch.{branch}.pushremote")).or(self.get("remote.pushdefault"))?;
        Some(format!("{remote}/{branch}"))
    }

    fn rebases(&self, branch: &str) -> bool {
        self.get(&format!("branch.{branch}.rebase"))
            .or(self.get("pull.rebase"))
            .is_some_and(|v| v != "false")
    }
}

fn status(repo: &Path, args: &[String], sequence: impl FnOnce() -> Option<Sequence>) -> Result<Loaded> {
    let head = ["HEAD".to_string()];
    let (status, unstaged, staged, stashes, recent, config, tag) = std::thread::scope(|s| {
        let status = s.spawn(|| crate::status(repo));
        let unstaged = s.spawn(|| text(repo, &["diff"], args, ""));
        let staged = s.spawn(|| text(repo, &["diff", "--cached"], args, ""));
        let stash = s.spawn(|| stashes(repo).unwrap_or_default());
        let recent = s.spawn(|| commits(repo, &["-n10"], &head).unwrap_or_default());
        let config = s.spawn(|| Config::read(repo));
        let tag = s.spawn(|| git(repo, ["describe", "--tags", "--long", "HEAD"]).ok());
        (status.join(), unstaged.join(), staged.join(), stash.join(), recent.join(), config.join(), tag.join())
    });
    let lost = |_| anyhow::anyhow!("a thread reading the status died");
    let status: Status = status.map_err(lost)??;
    let unstaged = diff::parse(&unstaged.map_err(lost)?.unwrap_or_default(), Side::Unstaged);
    let staged = diff::parse(&staged.map_err(lost)?.unwrap_or_default(), Side::Staged);
    let (stashes, recent, config) = (stashes.unwrap_or_default(), recent.unwrap_or_default(), config.unwrap_or_default());

    let branch = status.branch.clone().unwrap_or_default();
    let push = config.push(&branch).filter(|p| Some(p) != status.upstream.as_ref());
    // What is on one side and not the other, for the upstream and the push
    // remote. A name that does not exist yet answers nothing, which is right: a
    // branch never pushed has nothing to compare with.
    let apart = |other: &Option<String>| {
        let other = other.clone();
        move || {
            let other = other.filter(|o| !o.starts_with('-'))?;
            Some(std::thread::scope(|s| {
                let ahead = s.spawn(|| commits(repo, &["-n256"], &[format!("{other}..HEAD")]).unwrap_or_default());
                let behind = s.spawn(|| commits(repo, &["-n256"], &[format!("HEAD..{other}")]).unwrap_or_default());
                let tip = commits(repo, &["-n1"], std::slice::from_ref(&other)).ok().and_then(|mut c| c.pop());
                (ahead.join().unwrap_or_default(), behind.join().unwrap_or_default(), tip)
            }))
        }
    };
    let (up, down) = std::thread::scope(|s| {
        let up = s.spawn(apart(&status.upstream));
        let down = s.spawn(apart(&push));
        (up.join().ok().flatten(), down.join().ok().flatten())
    });
    let sequence = sequence();

    let mut t = Tree::default();
    let subject = |n: &Node| n.head.last().map(|c| c.text.clone()).unwrap_or_default();
    let mut header = |label: &str, kind, name: &str, face, rest: Vec<Cell>| {
        let mut head = vec![cell(format!("{label:<8}"), Face::Dim), cell(name, face), cell(" ", Face::Plain)];
        head.extend(rest);
        t.add(None, Node { kind, value: name.to_string(), head, ..Default::default() })
    };
    let mut margins: Vec<(usize, Vec<Cell>)> = Vec::new();
    let plain = |text: String| vec![cell(text, Face::Plain)];
    match (&status.branch, recent.first()) {
        _ if status.unborn => {
            let name = if branch.is_empty() { "HEAD" } else { &branch };
            header("Head:", "note", name, Face::Current, vec![cell("no commits yet", Face::Dim)]);
        }
        (Some(b), Some(c)) => drop(header("Head:", "branch", b, Face::Current, plain(subject(c)))),
        (_, Some(c)) => {
            let mut rest = vec![cell("detached ", Face::Warn)];
            rest.extend(plain(subject(c)));
            header("Head:", "commit", &c.value[..c.value.len().min(8)], Face::Hash, rest);
        }
        _ => {}
    }
    let tip = |side: &Option<(Vec<Node>, Vec<Node>, Option<Node>)>| match side {
        Some((_, _, Some(n))) => plain(subject(n)),
        _ => vec![cell("not there yet", Face::Dim)],
    };
    // How many commits each way, beside the name of where they would go.
    let far = |side: &Option<(Vec<Node>, Vec<Node>, Option<Node>)>| -> Vec<Cell> {
        let (ahead, behind) = side.as_ref().map_or((0, 0), |(a, b, _)| (a.len(), b.len()));
        let one = |n: usize, arrow: char, face| (n > 0).then(|| cell(format!(" {arrow}{n}"), face));
        [one(ahead, '↑', Face::Added), one(behind, '↓', Face::Changed)].into_iter().flatten().collect()
    };
    if let Some(name) = &status.upstream {
        let label = if config.rebases(&branch) { "Rebase:" } else { "Merge:" };
        let at = header(label, "branch", name, Face::Remote, tip(&up));
        margins.push((at, far(&up)));
    }
    if let Some(name) = &push {
        let at = header("Push:", "branch", name, Face::Remote, tip(&down));
        margins.push((at, far(&down)));
    }
    let tag = tag.ok().flatten().map(|t| String::from_utf8_lossy(&t).trim().to_string());
    if let Some((name, after, _)) = tag.as_deref().and_then(|t| {
        let mut f = t.rsplitn(3, '-');
        let (hash, after, name) = (f.next()?, f.next()?, f.next()?);
        Some((name, after, hash))
    }) {
        let rest = if after == "0" { vec![] } else { vec![cell(format!("({after} since)"), Face::Dim)] };
        header("Tag:", "tag", name, Face::Tag, rest);
    }
    for (at, cells) in margins {
        t.nodes[at].margin = cells;
    }
    if let Some(last) = t.nodes.last_mut() {
        last.gap = true;
    }

    if let Some(s) = &sequence {
        s.sections(&mut t);
    }

    if !status.untracked.is_empty() {
        let at = t.add(None, section("untracked", "Untracked files", status.untracked.len(), true));
        for path in &status.untracked {
            t.add(
                Some(at),
                Node {
                    kind: "file",
                    value: path.to_string_lossy().into_owned(),
                    head: vec![cell(show(path), Face::Path)],
                    body: if show(path).ends_with('/') { Body::Later } else { Body::None },
                    path: Some(path.clone()),
                    ..Default::default()
                },
            );
        }
    }
    for (kind, title, changes, mut diffs) in [
        ("unstaged", "Unstaged changes", &status.unstaged, unstaged),
        ("staged", "Staged changes", &status.staged, staged),
    ] {
        if changes.is_empty() {
            continue;
        }
        let at = t.add(None, section(kind, title, changes.len(), true));
        // git's status says which files and in what way; the diff says how. Two
        // questions asked at the same moment, so a file saved in between can be
        // in one and not the other, and is then listed without its hunks.
        for c in changes {
            let (what, from) = match &c.status {
                ChangeKind::Added => ("new file", None),
                ChangeKind::Modified => ("modified", None),
                ChangeKind::Deleted => ("deleted", None),
                ChangeKind::Renamed { from } => ("renamed", Some(from.as_path())),
                ChangeKind::Copied { from } => ("copied", Some(from.as_path())),
                ChangeKind::TypeChanged => ("typechange", None),
                ChangeKind::Unmerged => ("unmerged", None),
            };
            let head = file_head(what, face_of(what), &c.path, from);
            match diffs.iter().position(|d| d.path == c.path) {
                Some(i) => file(&mut t, Some(at), FileDiff { what, ..diffs.swap_remove(i) }, head, false),
                None => {
                    let value = c.path.to_string_lossy().into_owned();
                    t.add(Some(at), Node { kind: "file", value, head, path: Some(c.path.clone()), ..Default::default() });
                }
            }
        }
    }
    if !stashes.is_empty() {
        let at = t.add(None, section("stashes", "Stashes", stashes.len(), true));
        list(&mut t, Some(at), stashes);
    }
    let mut unpushed = false;
    for (name, side) in [(&status.upstream, up), (&push, down)] {
        let (Some(name), Some((ahead, behind, _))) = (name, side) else { continue };
        for (kind, title, commits) in [("unpulled", "Unpulled from", behind), ("unpushed", "Unpushed to", ahead)] {
            if commits.is_empty() {
                continue;
            }
            unpushed |= kind == "unpushed";
            let mut node = section(kind, title, 0, kind == "unpushed" || commits.len() <= RECENT);
            node.value = name.clone();
            node.head.push(cell(format!(" {name}"), Face::Remote));
            node.head.push(cell(format!(" ({})", commits.len()), Face::Dim));
            let at = t.add(None, node);
            list(&mut t, Some(at), commits);
        }
    }
    if !recent.is_empty() {
        let at = t.add(None, section("recent", "Recent commits", 0, !unpushed));
        list(&mut t, Some(at), recent);
    }
    let context = context(repo, sequence.as_ref());
    Ok(Loaded { tree: t, context, of: branch })
}

// ----------------------------------------------------------- the other pages

fn compare(repo: &Path, range: &[String], args: &[String], files_: &[String]) -> Result<(Tree, String)> {
    let mut argv = args.to_vec();
    for r in range {
        argv.push(if r == "--cached" { r.clone() } else { rev(r)?.to_string() });
    }
    argv.push("--".into());
    argv.extend(files_.iter().cloned());
    let side = match range {
        [] => Side::Unstaged,
        [one] if one == "--cached" => Side::Staged,
        _ => Side::Settled,
    };
    let diffs = diff::parse(&text(repo, &["diff"], &argv, "")?, side);
    let title = match range {
        [] => "Unstaged changes".to_string(),
        [one] if one == "--cached" => "Staged changes".into(),
        [one] if one == "HEAD" => "Changes in the working tree, since HEAD".into(),
        _ => format!("Changes in {}", range.join(" ")),
    };
    let mut t = Tree::default();
    let mut head = vec![cell(title, Face::Heading), cell("  ", Face::Plain)];
    match diffs.is_empty() {
        true => head.push(cell("nothing differs", Face::Dim)),
        false => head.extend(summary(&diffs).into_iter().map(|c| Cell { face: if c.face == Face::Heading { Face::Dim } else { c.face }, ..c })),
    }
    // `unstaged` and `staged` where they are, so that `s` and `u` on the heading
    // of this page mean what they mean on the status buffer's.
    let kind = match side {
        Side::Unstaged => "unstaged",
        Side::Staged => "staged",
        Side::Settled => "range",
    };
    t.add(None, Node { kind, head, gap: true, value: range.join(" "), ..Default::default() });
    let open = small(&diffs);
    files(&mut t, None, diffs, open);
    Ok((t, String::new()))
}

fn small(diffs: &[FileDiff]) -> bool {
    let (a, r) = total(diffs);
    a + r <= LARGE
}

fn commit(repo: &Path, name: &str, args: &[String], only: &[String]) -> Result<(Tree, String)> {
    let format = "--format=%H%x1f%D%x1f%an <%ae>%x1f%ad%x1f%cn <%ce>%x1f%cd%x1f%P%x1f%s%x1f%b%x1e";
    let mut argv: Vec<String> = vec![format.into(), "-p".into(), "-M".into(), "--diff-merges=first-parent".into(), "--decorate=full".into(), "--date=format:%a %d %b %Y %H:%M".into(), "--no-show-signature".into()];
    argv.extend(args.iter().cloned());
    // Of a merge, what it brought to the branch it is on: a diff whose hunks can
    // be applied and reversed, which those of a combined one cannot.
    // `^{commit}`, so that an annotated tag is the commit and not its own text.
    argv.push(format!("{}^{{commit}}", rev(name)?));
    argv.push("--".into());
    argv.extend(only.iter().cloned());
    let out = text(repo, &["show"], &argv, "")?;
    let (head, patch) = out.split_once('\u{1e}').context("git show said nothing")?;
    let f: Vec<&str> = head.splitn(9, '\u{1f}').collect();
    let [hash, names, author, authored, committer, committed, parents, subject, body] = f[..] else {
        bail!("cannot read what git says about {name}");
    };
    let mut t = Tree::default();
    // What it says, before who and when: that is what a page of a commit is of.
    let mut lines: Vec<Vec<Cell>> = body.trim_end().lines().map(|l| vec![cell(l, Face::Plain)]).collect();
    if lines.first().is_some_and(|l| !l[0].text.is_empty()) {
        lines.insert(0, vec![cell("", Face::Plain)]);
    }
    t.add(None, Node {
        kind: "message",
        value: hash.into(),
        head: vec![cell(subject, Face::Heading)],
        body: if lines.is_empty() { Body::None } else { Body::Rows(lines) },
        open: true,
        gap: true,
        ..Default::default()
    });
    let mut first = vec![cell(format!("{:<8}", "Hash:"), Face::Dim), cell(hash, Face::Hash), cell(" ", Face::Plain)];
    first.extend(decorations(names));
    let row = |label: &str, text: &str, face| vec![cell(format!("{label:<8}"), Face::Dim), cell(text, face)];
    let mut rows = vec![{
        let mut r = row("Author:", author, Face::Author);
        r.push(cell(format!("  {authored}"), Face::Dim));
        r
    }];
    if (committer, committed) != (author, authored) {
        let mut r = row("Commit:", committer, Face::Author);
        r.push(cell(format!("  {committed}"), Face::Dim));
        rows.push(r);
    }
    t.add(None, Node { kind: "commit", value: hash.into(), head: first, body: Body::Rows(rows), open: true, ..Default::default() });
    for p in parents.split_whitespace() {
        let head = row("Parent:", &p[..p.len().min(8)], Face::Hash);
        t.add(None, Node { kind: "commit", value: p.into(), head, ..Default::default() });
    }
    if let Some(last) = t.nodes.last_mut() {
        last.gap = true;
    }
    let diffs = diff::parse(patch, Side::Settled);
    t.add(None, Node { kind: "stat", head: summary(&diffs), gap: true, ..Default::default() });
    let open = small(&diffs);
    files(&mut t, None, diffs, open);
    Ok((t, hash.to_string()))
}

fn stash(repo: &Path, name: &str, args: &[String]) -> Result<(Tree, String)> {
    let mut t = Tree::default();
    let one = stashes(repo)?.into_iter().find(|n| n.value == name).with_context(|| format!("no {name}"))?;
    t.add(None, Node { body: Body::None, gap: true, ..one });
    let out = text(repo, &["stash", "show", "-p", "--include-untracked"], args, rev(name)?)?;
    let diffs = diff::parse(&out, Side::Settled);
    t.add(None, Node { kind: "stat", head: summary(&diffs), gap: true, ..Default::default() });
    let open = small(&diffs);
    files(&mut t, None, diffs, open);
    Ok((t, String::new()))
}

fn log(repo: &Path, args: &[String], revs: &[String], only: &[String]) -> Result<(Tree, String)> {
    let mut argv: Vec<String> = ["log", "--decorate=full", "--no-color", "--no-show-signature"].map(String::from).into();
    argv.push(format!("--format=%x1e{COMMIT}"));
    // What would put something else between the commits. `TAB` shows a diff.
    let noisy = |a: &str| ["-p", "--patch", "--stat", "--color", "--format", "--pretty", "--oneline"].iter().any(|n| a.starts_with(n));
    argv.extend(args.iter().filter(|a| !noisy(a)).cloned());
    for r in revs {
        // `--all` and `--branches` are what a log may be of besides revisions.
        let all = ["--all", "--branches", "--tags", "--remotes"].iter().any(|a| r == a || r.starts_with(&format!("{a}=")));
        argv.push(if all { r.clone() } else { rev(r)?.to_string() });
    }
    argv.push("--".into());
    argv.extend(only.iter().cloned());
    let out = String::from_utf8_lossy(&git(repo, argv)?).into_owned();
    let mut t = Tree::default();
    for line in out.lines() {
        match line.split_once('\u{1e}') {
            Some((graph, rest)) => {
                if let Some(n) = commit_node(rest, graph_cells(graph)) {
                    t.add(None, n);
                }
            }
            // A line of the graph with no commit on it belongs to the one above,
            // so that `n` steps from commit to commit over it.
            None if !line.trim().is_empty() => {
                let Some(last) = t.nodes.last_mut() else { continue };
                // The first cell of a commit is its hash, and the graph after it.
                let width = last.head.first().map_or(8, |c| c.text.chars().count()) + 1;
                let mut row = vec![cell(" ".repeat(width), Face::Plain)];
                row.extend(graph_cells(line));
                last.trail.push(row);
            }
            None => {}
        }
    }
    if t.nodes.is_empty() {
        t.add(None, Node { kind: "note", head: vec![cell("no commits", Face::Dim)], ..Default::default() });
    }
    Ok((t, String::new()))
}

/// The graph's lines, each column in its own colour and drawn as lines are.
fn graph_cells(graph: &str) -> Vec<Cell> {
    graph
        .trim_end_matches('\u{1e}')
        .chars()
        .enumerate()
        .map(|(i, c)| {
            let c = match c {
                '*' => '●',
                '|' => '│',
                '/' => '╱',
                '\\' => '╲',
                '_' => '─',
                c => c,
            };
            cell(c, Face::Graph((i / 2) as u8))
        })
        .collect()
}

fn reflog(repo: &Path, of: &str) -> Result<(Tree, String)> {
    let out = git(repo, ["reflog", "show", "-n500", "--format=%H%x1f%h%x1f%gd%x1f%gs%x1f%an%x1f%at", rev(of)?, "--"])?;
    let mut t = Tree::default();
    for line in String::from_utf8_lossy(&out).lines() {
        let f: Vec<&str> = line.splitn(6, '\u{1f}').collect();
        let [hash, short, at, what, author, time] = f[..] else { continue };
        let (verb, rest) = what.split_once(": ").unwrap_or((what, ""));
        let face = match verb.split([' ', '(']).next().unwrap_or("") {
            "commit" => Face::Added,
            "reset" => Face::Error,
            "checkout" => Face::Branch,
            "rebase" | "cherry-pick" | "merge" | "pull" => Face::Changed,
            _ => Face::Dim,
        };
        let head = vec![
            cell(short, Face::Hash),
            cell(format!(" {at:<10} "), Face::Dim),
            cell(format!("{verb:<16} "), face),
            cell(rest, Face::Plain),
        ];
        let node = Node { kind: "commit", value: hash.into(), head, margin: margin(author, time), body: Body::Later, ..Default::default() };
        t.add(None, node);
    }
    Ok((t, String::new()))
}

fn cherry(repo: &Path, upstream: &str, head: &str) -> Result<(Tree, String)> {
    let marks = git(repo, ["cherry", rev(upstream)?, rev(head)?])?;
    let nodes = commits(repo, &["--no-merges"], &[format!("{upstream}..{head}")])?;
    let mut t = Tree::default();
    let title = format!("Commits in {head} that are not in {upstream}");
    let at = t.add(None, section("range", title, nodes.len(), true));
    let marks = String::from_utf8_lossy(&marks).into_owned();
    for mut n in nodes {
        // `-` is a commit whose change is there already under another hash.
        let there = marks.lines().any(|l| l.strip_prefix("- ") == Some(&n.value));
        n.head.insert(0, if there { cell("- ", Face::Removed) } else { cell("+ ", Face::Added) });
        t.add(Some(at), n);
    }
    Ok((t, String::new()))
}

fn refs(repo: &Path) -> Result<Tree> {
    let format = "--format=%(HEAD)%1f%(refname)%1f%(objectname:short)%1f%(upstream:short)%1f%(upstream:track,nobracket)%1f%(symref)%1f%(authorname)%1f%(creatordate:unix)%1f%(contents:subject)";
    let (out, urls) = std::thread::scope(|s| {
        let out = s.spawn(|| git(repo, ["for-each-ref", format, "refs/heads", "refs/remotes", "refs/tags"]));
        let urls = git(repo, ["config", "-z", "--get-regexp", r"^remote\..*\.url$"]).unwrap_or_default();
        (out.join(), urls)
    });
    let out = out.map_err(|_| anyhow::anyhow!("the thread reading refs died"))??;
    let out = String::from_utf8_lossy(&out).into_owned();
    let mut remotes: Vec<(String, String)> = String::from_utf8_lossy(&urls)
        .split('\0')
        .filter_map(|r| r.split_once('\n'))
        .map(|(k, url)| (k.trim_start_matches("remote.").trim_end_matches(".url").to_string(), url.to_string()))
        .collect();
    remotes.dedup_by(|a, b| a.0 == b.0);

    let rows: Vec<Vec<&str>> = out.lines().map(|l| l.splitn(9, '\u{1f}').collect::<Vec<_>>()).filter(|f| f.len() == 9).collect();
    let mut t = Tree::default();
    let under = |prefix: &str| -> Vec<(String, &Vec<&str>)> {
        rows.iter()
            .filter(|f| f[5].is_empty())
            .filter_map(|f| Some((f[1].strip_prefix(prefix)?.to_string(), f)))
            .collect()
    };
    let locals = under("refs/heads/");
    let width = |names: &[(String, &Vec<&str>)]| names.iter().map(|(n, _)| n.chars().count()).max().unwrap_or(0).clamp(12, 40);
    let branch_rows = |t: &mut Tree, at, names: Vec<(String, &Vec<&str>)>, face: Face, prefix: &str| {
        let w = width(&names);
        for (name, f) in names {
            let here = f[0] == "*";
            let mut head = vec![
                cell(if here { "● " } else { "  " }, Face::Current),
                cell(format!("{name:<w$} "), if here { Face::Current } else { face }),
                cell(format!("{} ", f[2]), Face::Hash),
            ];
            if !f[3].is_empty() {
                head.push(cell(f[3], Face::Remote));
                head.push(cell(if f[4].is_empty() { " ".into() } else { format!(" {} ", f[4]) }, if f[4] == "gone" { Face::Error } else { Face::Changed }));
            }
            head.push(cell(f[8], Face::Plain));
            let kind = if face == Face::Tag { "tag" } else { "branch" };
            let body = if here { Body::None } else { Body::Later };
            t.add(Some(at), Node { kind, value: format!("{prefix}{name}"), head, margin: margin(f[6], f[7]), body, ..Default::default() });
        }
    };
    let at = t.add(None, section("branches", "Branches", locals.len(), true));
    branch_rows(&mut t, at, locals, Face::Branch, "");
    for (remote, url) in &remotes {
        let names = under(&format!("refs/remotes/{remote}/"));
        let mut node = section("remote", "Remote ", 0, true);
        node.value = remote.clone();
        node.head.push(cell(remote.as_str(), Face::Remote));
        node.head.push(cell(format!(" ({}) {url}", names.len()), Face::Dim));
        let at = t.add(None, node);
        branch_rows(&mut t, at, names, Face::Remote, &format!("{remote}/"));
    }
    let mut tags = under("refs/tags/");
    tags.sort_by_key(|(_, f)| std::cmp::Reverse(f[7].parse::<i64>().unwrap_or(0)));
    if !tags.is_empty() {
        let at = t.add(None, section("tags", "Tags", tags.len(), true));
        branch_rows(&mut t, at, tags, Face::Tag, "");
    }
    Ok(t)
}

fn blame(repo: &Path, at: &str, file: &str) -> Result<(Tree, String)> {
    let mut argv = vec!["blame", "--porcelain", "-M"];
    if !at.is_empty() {
        argv.push(rev(at)?);
    }
    argv.extend(["--", file]);
    let out = String::from_utf8_lossy(&git(repo, argv)?).into_owned();
    let mut known: std::collections::HashMap<String, [String; 4]> = Default::default();
    let mut t = Tree::default();
    let (mut hash, mut orig) = (String::new(), 0usize);
    let (mut previous, mut names): (std::collections::HashMap<String, String>, std::collections::HashMap<String, String>) = Default::default();
    for line in out.lines() {
        if let Some(code) = line.strip_prefix('\t') {
            let new = t.nodes.last().is_none_or(|n| n.value != hash);
            if new {
                let [author, time, subject, _] = known.get(&hash).cloned().unwrap_or_default();
                let dirty = hash.bytes().all(|b| b == b'0');
                let head = match dirty {
                    true => vec![cell("not committed yet", Face::Warn)],
                    false => vec![cell(format!("{} ", &hash[..hash.len().min(8)]), Face::Hash), cell(subject, Face::Plain)],
                };
                t.add(None, Node {
                    kind: "chunk",
                    value: hash.clone(),
                    head,
                    margin: if dirty { vec![] } else { margin(&author, &time) },
                    open: true,
                    path: names.get(&hash).map(PathBuf::from),
                    data: vec![orig.to_string(), previous.get(&hash).cloned().unwrap_or_default()],
                    ..Default::default()
                });
            }
            let last = t.nodes.last_mut().expect("added above");
            if last.body == Body::None {
                last.body = Body::Rows(Vec::new());
            }
            if let Body::Rows(rows) = &mut last.body {
                rows.push(vec![cell(code, Face::Plain)]);
            }
            continue;
        }
        let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
        let mut set = |i: usize| known.entry(hash.clone()).or_default()[i] = rest.to_string();
        match key {
            "author" => set(0),
            "author-time" => set(1),
            "summary" => set(2),
            "previous" => drop(previous.insert(hash.clone(), rest.to_string())),
            "filename" => drop(names.insert(hash.clone(), rest.to_string())),
            k if k.len() >= 40 && k.bytes().all(|b| b.is_ascii_hexdigit()) => {
                hash = k.to_string();
                orig = rest.split(' ').next().and_then(|n| n.parse().ok()).unwrap_or(1);
            }
            _ => {}
        }
    }
    Ok((t, String::new()))
}

/// A file as it was in `at`.
pub fn blob(repo: &Path, at: &str, file: &str) -> Result<String> {
    let out = git(repo, ["show", &format!("{}:{file}", rev(at)?)])?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

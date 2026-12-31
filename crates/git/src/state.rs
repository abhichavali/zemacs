//! What is half done in a repository: a merge, a rebase, a cherry-pick, a
//! revert, a run of `git am`, a bisection.
//!
//! There is no porcelain that reports any of them. Each leaves its own files in
//! the git directory while it lasts, and this reads those.

use std::fs;
use std::path::{Path, PathBuf};

use crate::tree::{cell, Body, Face, Node, Tree};
use crate::{commit_of, git_dir, Commit};

/// One thing under way.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sequence {
    /// `merge`, `rebase`, `cherry-pick`, `revert`, `am`, or nothing when only a
    /// bisection is. The words `:when` asks about in a transient.
    pub word: &'static str,
    pub bisect: bool,
    /// "Rebasing main onto 1a2b3c4 (2/5)".
    pub title: String,
    /// The commit it stopped on.
    pub stopped: Option<Commit>,
    /// Paths with conflicts still in them.
    pub conflicts: Vec<PathBuf>,
    /// The steps to come: what to do, the commit, its subject.
    pub todo: Vec<(String, String, String)>,
    /// `git bisect`'s own account of itself so far.
    pub bisected: Vec<String>,
}

pub fn sequence(repo: &Path) -> Option<Sequence> {
    let dir = git_dir(repo).ok()?;
    let read = |name: &str| -> Option<String> {
        let text = fs::read_to_string(dir.join(name)).ok()?.trim().to_string();
        (!text.is_empty()).then_some(text)
    };
    let short = |hash: &str| hash.chars().take(8).collect::<String>();
    let number = |name: &str| read(name).and_then(|n| n.parse::<usize>().ok());
    let mut out = Sequence::default();
    if dir.join("rebase-merge").is_dir() {
        let of = |name: &str| read(&format!("rebase-merge/{name}"));
        out.word = "rebase";
        out.todo = of("git-rebase-todo").map(|t| steps(&t)).unwrap_or_default();
        let done = of("done").map_or(0, |t| steps(&t).len());
        let what = of("head-name").map_or("HEAD".into(), |n| n.trim_start_matches("refs/heads/").to_string());
        let onto = of("onto").map(|h| short(&h)).unwrap_or_default();
        out.title = format!("Rebasing {what} onto {onto} ({done}/{})", done + out.todo.len());
        out.stopped = of("stopped-sha").and_then(|sha| commit_of(repo, &sha).ok());
    } else if dir.join("rebase-apply").is_dir() {
        let am = dir.join("rebase-apply/applying").exists();
        out.word = if am { "am" } else { "rebase" };
        let (next, last) = (number("rebase-apply/next").unwrap_or(0), number("rebase-apply/last").unwrap_or(0));
        out.title = format!("{} ({next}/{last})", if am { "Applying patches" } else { "Rebasing" });
    } else if let Some(head) = read("MERGE_HEAD") {
        out.word = "merge";
        // "Merge branch 'topic'" is what git has written for the message.
        let what = read("MERGE_MSG").and_then(|m| m.lines().next().map(|l| l.replacen("Merge", "Merging", 1)));
        out.title = what.unwrap_or_else(|| format!("Merging {}", short(&head)));
    } else if let Some(head) = read("CHERRY_PICK_HEAD") {
        out.word = "cherry-pick";
        out.stopped = commit_of(repo, &head).ok();
        out.title = "Cherry-picking".into();
    } else if let Some(head) = read("REVERT_HEAD") {
        out.word = "revert";
        out.stopped = commit_of(repo, &head).ok();
        out.title = "Reverting".into();
    } else if let Some(todo) = read("sequencer/todo") {
        // Between two commits of a run, when the one that stopped was committed
        // by hand.
        out.todo = steps(&todo);
        out.word = if todo.starts_with("revert") { "revert" } else { "cherry-pick" };
        out.title = if out.word == "revert" { "Reverting".into() } else { "Cherry-picking".into() };
    }
    if out.word == "cherry-pick" || out.word == "revert" {
        out.todo = read("sequencer/todo").map(|t| steps(&t)).unwrap_or_default().into_iter().skip(1).collect();
    }
    if let Some(log) = read("BISECT_LOG") {
        out.bisect = true;
        out.bisected = log.lines().filter(|l| l.starts_with("# ")).map(|l| l[2..].to_string()).collect();
    }
    if out.word.is_empty() && !out.bisect {
        return None;
    }
    if !out.word.is_empty() {
        let list = crate::git(repo, ["diff", "--name-only", "--diff-filter=U", "--no-color", "-z"]).unwrap_or_default();
        out.conflicts = list.split(|&b| b == 0).filter(|f| !f.is_empty()).map(crate::to_path).collect();
    }
    Some(out)
}

/// The steps of a todo list: `pick 1a2b3c subject`.
fn steps(text: &str) -> Vec<(String, String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut f = l.splitn(3, char::is_whitespace);
            let mut next = || f.next().unwrap_or("").to_string();
            (next(), next(), next())
        })
        .collect()
}

impl Sequence {
    /// What the status buffer says about it, above everything else there.
    pub(crate) fn sections(&self, t: &mut Tree) {
        if !self.word.is_empty() {
            // The keys are the transients' own, said here because this is the
            // one moment somebody who does not know them has to act.
            let (go, skip, stop) = match self.word {
                "merge" => ("m m", "", "m a"),
                "rebase" => ("r r", "r s", "r a"),
                "cherry-pick" => ("A A", "A s", "A a"),
                "revert" => ("V V", "V s", "V a"),
                _ => ("w w", "w s", "w a"),
            };
            let mut advice = match self.conflicts.len() {
                0 => vec![cell(go, Face::Key), cell(" to go on", Face::Dim)],
                n => vec![
                    cell(format!("{n} conflict{} to resolve and stage, then ", if n == 1 { "" } else { "s" }), Face::Dim),
                    cell(go, Face::Key),
                ],
            };
            for (key, what) in [(skip, " to skip this one"), (stop, " to give up")] {
                if !key.is_empty() {
                    advice.extend([cell(", ", Face::Dim), cell(key, Face::Key), cell(what, Face::Dim)]);
                }
            }
            let mut rows = vec![advice];
            if let Some(c) = &self.stopped {
                rows.push(vec![cell("stopped at ", Face::Dim), cell(format!("{} ", c.hash), Face::Hash), cell(&c.subject, Face::Plain)]);
            }
            let head = vec![cell(&self.title, Face::Warn)];
            let at = t.add(None, Node { kind: "sequence", value: self.word.into(), head, body: Body::Rows(rows), open: true, gap: true, ..Default::default() });
            for (step, hash, subject) in &self.todo {
                let head = vec![cell(format!("{step:<7} "), Face::Changed), cell(format!("{} ", hash.chars().take(8).collect::<String>()), Face::Hash), cell(subject, Face::Plain)];
                let commit = !hash.is_empty() && hash.bytes().all(|b| b.is_ascii_hexdigit());
                t.add(Some(at), Node { kind: if commit { "commit" } else { "note" }, value: hash.clone(), head, body: if commit { Body::Later } else { Body::None }, ..Default::default() });
            }
        }
        if self.bisect {
            let keys = [("B g", " good, "), ("B b", " bad, "), ("B k", " skip, "), ("B r", " to end it")];
            let mut rows = vec![keys.iter().flat_map(|(key, what)| [cell(*key, Face::Key), cell(*what, Face::Dim)]).collect::<Vec<_>>()];
            rows.extend(self.bisected.iter().map(|l| vec![cell(l, Face::Plain)]));
            t.add(None, Node { kind: "bisect", head: vec![cell("Bisecting", Face::Warn)], body: Body::Rows(rows), open: true, gap: true, ..Default::default() });
        }
    }
}

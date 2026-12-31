//! What `s`, `u`, `x`, `-` and `a` do to the thing under the cursor or to what is
//! selected: which it is, and the git that does it.
//!
//! One set of rules for every buffer with a diff in it. Whether a hunk can be
//! staged depends on what the diff compares and not on which buffer shows it, so
//! the unstaged changes in a diff buffer stage as they do in the status.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use zemacs_core::Editor;
use zemacs_git::{self as git, Side, Step};

use super::view::View;
use super::Work;

/// Which of the places a change can be this one is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Untracked,
    Unstaged,
    Staged,
    /// In a commit or a stash: there to be read, applied and reversed.
    Settled,
}

/// What a command is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Whole files, all of one area. `every` when they are all there are in it.
    Files { area: Area, files: Vec<PathBuf>, every: bool },
    /// Hunks of one file, or some lines of one hunk.
    Hunks { diff: usize, hunks: Vec<usize> },
    Lines { diff: usize, hunk: usize, lines: Vec<usize> },
    /// Not part of a diff: a branch, a stash, a commit. Lisp's to deal with.
    Thing(&'static str),
}

impl View {
    fn area(&self, node: usize) -> Area {
        let t = &self.tree;
        for i in t.ancestors(node) {
            if let Some(d) = t.nodes[i].diff {
                return match t.diffs[d].side {
                    Side::Unstaged => Area::Unstaged,
                    Side::Staged => Area::Staged,
                    Side::Settled => Area::Settled,
                };
            }
            match t.nodes[i].kind {
                "untracked" => return Area::Untracked,
                "unstaged" => return Area::Unstaged,
                "staged" => return Area::Staged,
                _ => {}
            }
        }
        Area::Settled
    }

    /// The sections, or the lines of one hunk, that a command is about: what is
    /// selected, or the section the cursor is in.
    pub fn targets(&self, editor: &Editor) -> Result<Vec<Target>> {
        let Some(here) = self.node_at(editor) else { bail!("nothing here") };
        let selected = editor.selection().filter(|_| editor.mode.is_visual());
        let mut nodes = vec![here];
        if let Some((a, b)) = selected {
            let row = |at: usize| editor.buffer.text.char_to_line(at.min(editor.buffer.len_chars()));
            let (first, last) = (row(a), row(b.saturating_sub(1).max(a)));
            let of = |r: usize| self.lines.get(r).and_then(|l| l.node);
            // Inside one hunk a selection is of lines. From its heading on too:
            // `V` there and `j` twice is a way of saying "these".
            if let (Some(x), Some(y)) = (of(first), of(last)) {
                if x == y && self.tree.nodes[x].kind == "hunk" && first != last || (x == y && self.lines[first].at > 0) {
                    if let git::Body::Hunk(diff, hunk) = self.tree.nodes[x].body {
                        let lines = self.lines[first..=last].iter().map(|l| l.at).filter(|&at| at > 0).collect();
                        return Ok(vec![Target::Lines { diff, hunk, lines }]);
                    }
                }
            }
            nodes = self.between(first, last);
        }
        if nodes.is_empty() {
            bail!("the selection is not of things side by side");
        }
        Ok(self.gather(&nodes))
    }

    /// The siblings two lines are in or between.
    fn between(&self, first: usize, last: usize) -> Vec<usize> {
        let up = |r: usize| self.lines.get(r).and_then(|l| l.node).map(|n| self.tree.ancestors(n).collect::<Vec<_>>()).unwrap_or_default();
        let (a, b) = (up(first), up(last));
        let meet = a.iter().enumerate().find_map(|(i, x)| b.iter().position(|y| y == x).map(|j| (i, j)));
        let (from, to) = match meet {
            Some((0, _)) | Some((_, 0)) => return meet.map(|(i, _)| a[i]).into_iter().collect(),
            Some((i, j)) => (a[i - 1], b[j - 1]),
            None => match (a.last(), b.last()) {
                (Some(&x), Some(&y)) => (x, y),
                _ => return Vec::new(),
            },
        };
        let parent = self.tree.nodes[from].parent;
        (from..=to).filter(|&i| self.tree.nodes[i].parent == parent).collect()
    }

    /// Sections as targets, the ones that go together in one.
    fn gather(&self, nodes: &[usize]) -> Vec<Target> {
        let t = &self.tree;
        let mut out: Vec<Target> = Vec::new();
        for &n in nodes {
            let node = &t.nodes[n];
            let (files, every): (Vec<usize>, bool) = match node.kind {
                "file" => (vec![n], false),
                "untracked" | "unstaged" | "staged" => {
                    // A diff buffer's heading stands beside its files and not over them.
                    let inside: Vec<usize> = t.children(Some(n)).collect();
                    let beside = || t.children(None).filter(|&i| t.nodes[i].kind == "file").collect();
                    (if inside.is_empty() { beside() } else { inside }, true)
                }
                "hunk" => {
                    let git::Body::Hunk(diff, hunk) = node.body else { continue };
                    match out.last_mut() {
                        Some(Target::Hunks { diff: d, hunks }) if *d == diff => hunks.push(hunk),
                        _ => out.push(Target::Hunks { diff, hunks: vec![hunk] }),
                    }
                    continue;
                }
                kind => {
                    out.push(Target::Thing(kind));
                    continue;
                }
            };
            let area = files.first().map_or(self.area(n), |&f| self.area(f));
            let names = files.iter().filter_map(|&f| t.nodes[f].path.clone());
            match out.last_mut() {
                Some(Target::Files { area: a, files, every: e }) if *a == area => {
                    files.extend(names);
                    *e |= every;
                }
                _ => out.push(Target::Files { area, files: names.collect(), every }),
            }
        }
        out
    }

    fn area_of(&self, target: &Target) -> Option<Area> {
        Some(match target {
            Target::Files { area, .. } => *area,
            Target::Hunks { diff, .. } | Target::Lines { diff, .. } => match self.tree.diffs[*diff].side {
                Side::Unstaged => Area::Unstaged,
                Side::Staged => Area::Staged,
                Side::Settled => Area::Settled,
            },
            Target::Thing(_) => return None,
        })
    }

    /// The patch a target of hunks, lines or settled files amounts to.
    fn patch(&self, target: &Target, reverse: bool) -> Result<String> {
        Ok(match target {
            Target::Files { files, .. } => {
                let whole = self.tree.diffs.iter().filter(|d| files.contains(&d.path) && d.side == Side::Settled);
                whole.map(|d| d.whole()).collect()
            }
            Target::Hunks { diff, hunks } => {
                let d = &self.tree.diffs[*diff];
                hunks.iter().fold(d.preamble.clone(), |all, &h| all + &d.hunks[h].body)
            }
            Target::Lines { diff, hunk, lines } => self.tree.diffs[*diff].partial(*hunk, lines, reverse)?,
            Target::Thing(kind) => bail!("a {kind} is not a change"),
        })
    }

    /// `git apply` with what this page's diff needs to be a patch.
    fn apply(&self, flags: &[&str], patch: String) -> Step {
        let bare = self.page.as_ref().is_some_and(|p| p.args().iter().any(|a| a == "-U0"));
        let mut flags = flags.to_vec();
        // Without lines around it a hunk says only where it goes.
        flags.extend(bare.then_some("--unidiff-zero"));
        Step::apply(&flags, patch)
    }

    pub fn stage(&self, targets: &[Target]) -> Result<Work> {
        let mut steps = Vec::new();
        for t in targets {
            match (self.area_of(t), t) {
                (None, t) => bail!("cannot stage {}", said(t)),
                (Some(Area::Staged), _) => bail!("already staged"),
                (Some(Area::Settled), _) => bail!("this is not a change in the working tree; `a` applies it to that"),
                // `-u` rather than every name: a section of a thousand files is
                // one argument, and none of them can be added by mistake.
                (Some(Area::Unstaged), Target::Files { every: true, .. }) => steps.push(Step::git(["add", "-u", "."])),
                (_, Target::Files { files, .. }) => steps.push(on(&["add", "-A"], files)),
                (_, t) => steps.push(self.apply(&["--cached"], self.patch(t, false)?)),
            }
        }
        Ok(Work::new(&self.repo, steps))
    }

    pub fn unstage(&self, targets: &[Target]) -> Result<Work> {
        let mut steps = Vec::new();
        for t in targets {
            match (self.area_of(t), t) {
                (None, t) => bail!("cannot unstage {}", said(t)),
                (Some(Area::Staged), Target::Files { files, every, .. }) => {
                    let mut all = files.clone();
                    // Both names of a renamed file, or half of it stays.
                    all.extend(self.tree.diffs.iter().filter(|d| d.side == Side::Staged && files.contains(&d.path)).filter_map(|d| d.from.clone()));
                    steps.push(match (self.unborn(), every) {
                        (true, _) => on(&["rm", "--cached", "-r", "-q"], &all),
                        (false, true) => Step::git(["reset", "-q"]),
                        (false, false) => on(&["reset", "-q"], &all),
                    });
                }
                (Some(Area::Staged), t) => steps.push(self.apply(&["--cached", "-R"], self.patch(t, true)?)),
                _ => bail!("not staged"),
            }
        }
        Ok(Work::new(&self.repo, steps))
    }

    fn unborn(&self) -> bool {
        self.tree.nodes.first().is_some_and(|n| n.kind == "note")
    }

    /// Put things back as they were before they were changed. What of it has no
    /// copy anywhere, a file git was never given, goes to the trash.
    pub fn discard(&self, targets: &[Target]) -> Result<Work> {
        let mut steps = Vec::new();
        for t in targets {
            match (self.area_of(t), t) {
                (None, t) => bail!("cannot discard {}", said(t)),
                (Some(Area::Settled), _) => bail!("this is already committed; `-` reverses it in the working tree"),
                (Some(Area::Untracked), Target::Files { files, .. }) => steps.push(Step::Trash(files.clone())),
                (Some(Area::Unstaged), Target::Files { files, .. }) => {
                    let (clash, rest): (Vec<_>, Vec<_>) = files.iter().cloned().partition(|f| self.is(f, "unmerged"));
                    if !clash.is_empty() {
                        bail!("{} has conflicts: `E o` takes our side and `E t` theirs", show(&clash));
                    }
                    steps.push(on(&["checkout"], &rest));
                }
                (Some(Area::Staged), Target::Files { files, .. }) => {
                    for f in files {
                        let d = self.tree.diffs.iter().find(|d| d.side == Side::Staged && d.path == *f);
                        if self.changed_twice(f) {
                            let whole = d.filter(|d| d.what == "modified").with_context(|| {
                                format!("{} has unstaged changes as well: stage or discard those first", f.display())
                            })?;
                            steps.extend(self.out_of_both(whole.whole()));
                            continue;
                        }
                        let from = d.and_then(|d| d.from.clone());
                        // Out of the index first, whatever it is; then the file.
                        let both: Vec<PathBuf> = std::iter::once(f.clone()).chain(from.clone()).collect();
                        let new = d.is_some_and(|d| matches!(d.what, "new file" | "renamed" | "copied"));
                        steps.push(on(if self.unborn() { &["rm", "--cached", "-q"] } else { &["reset", "-q"] }, &both));
                        if new {
                            steps.push(Step::Trash(vec![f.clone()]));
                        }
                        let back: Vec<PathBuf> = if new { from.into_iter().collect() } else { vec![f.clone()] };
                        if !back.is_empty() && d.is_none_or(|d| d.what != "copied") {
                            steps.push(on(&["checkout"], &back));
                        }
                    }
                }
                (Some(Area::Unstaged), t) => steps.push(self.apply(&["-R"], self.patch(t, true)?)),
                (Some(Area::Staged), t) => {
                    let patch = self.patch(t, true)?;
                    match t {
                        Target::Hunks { diff, .. } | Target::Lines { diff, .. } if self.changed_twice(&self.tree.diffs[*diff].path) => {
                            steps.extend(self.out_of_both(patch));
                        }
                        _ => steps.push(self.apply(&["--index", "-R"], patch)),
                    }
                }
                _ => bail!("nothing to discard"),
            }
        }
        let what: Vec<String> = targets.iter().map(|t| self.named(t)).collect();
        let gone = targets.iter().all(|t| self.area_of(t) == Some(Area::Untracked));
        let question = if gone { format!("Move {} to the trash?", what.join(" and ")) } else { format!("Discard {}?", what.join(" and ")) };
        Ok(Work::new(&self.repo, steps).asking(question))
    }

    /// Whether a file has changes that are not staged beside the ones that are.
    fn changed_twice(&self, file: &Path) -> bool {
        let t = &self.tree;
        (0..t.nodes.len()).any(|i| t.nodes[i].kind == "file" && self.area(i) == Area::Unstaged && t.nodes[i].path.as_deref() == Some(file))
    }

    /// Take a staged change out of the file and then out of the index.
    ///
    /// `--index` wants the two to be the same, and here they are not. The file
    /// goes first: a patch goes in whole or not at all, so when what is not
    /// staged is on the same lines, git says so and nothing has happened yet.
    /// The index cannot refuse, for the patch was made from it.
    fn out_of_both(&self, patch: String) -> [Step; 2] {
        [self.apply(&["-R"], patch.clone()), self.apply(&["--cached", "-R"], patch)]
    }

    fn is(&self, file: &Path, what: &str) -> bool {
        self.tree.diffs.iter().any(|d| d.path == file && d.what == what)
    }

    /// Undo a change in the working tree, wherever it is recorded.
    pub fn reverse(&self, targets: &[Target]) -> Result<Work> {
        let mut steps = Vec::new();
        for t in targets {
            match (self.area_of(t), t) {
                (Some(Area::Unstaged), _) => return self.discard(targets),
                (Some(Area::Untracked), _) => bail!("git has nothing to put back"),
                (Some(Area::Staged), Target::Files { files, .. }) => {
                    let diffs = self.tree.diffs.iter().filter(|d| d.side == Side::Staged && files.contains(&d.path));
                    steps.push(self.apply(&["-R"], diffs.map(|d| d.whole()).collect()));
                }
                (_, t) => steps.push(self.apply(&["-R"], self.patch(t, true)?)),
            }
        }
        let what: Vec<String> = targets.iter().map(|t| self.named(t)).collect();
        Ok(Work::new(&self.repo, steps).asking(format!("Reverse {} in the working tree?", what.join(" and "))))
    }

    /// Make a change again in the working tree: part of a commit or a stash.
    pub fn reapply(&self, targets: &[Target]) -> Result<Work> {
        let mut steps = Vec::new();
        for t in targets {
            match self.area_of(t) {
                Some(Area::Settled) => steps.push(self.apply(&[], self.patch(t, false)?)),
                _ => bail!("this change is in the working tree already"),
            }
        }
        Ok(Work::new(&self.repo, steps))
    }

    /// `2 hunks of a.rs`, for a question.
    fn named(&self, t: &Target) -> String {
        let of = |d: &usize| self.tree.diffs[*d].path.display().to_string();
        let many = |n: usize, one: &str| if n == 1 { format!("a {one}") } else { format!("{n} {one}s") };
        match t {
            Target::Files { files, area, .. } => {
                let staged = if *area == Area::Staged { "the staged changes to " } else if *area == Area::Untracked { "" } else { "the changes to " };
                format!("{staged}{}", show(files))
            }
            Target::Hunks { diff, hunks } => format!("{} of {}", many(hunks.len(), "hunk"), of(diff)),
            Target::Lines { diff, lines, hunk } => {
                let d = &self.tree.diffs[*diff];
                let changed = d.hunks[*hunk].body.lines().enumerate().filter(|(i, l)| lines.contains(i) && l.starts_with(['+', '-'])).count();
                format!("{} of {}", many(changed, "line"), of(diff))
            }
            Target::Thing(kind) => format!("this {kind}"),
        }
    }
}

fn said(t: &Target) -> String {
    match t {
        Target::Thing(kind) => format!("a {kind}"),
        _ => "that".into(),
    }
}

fn show(files: &[PathBuf]) -> String {
    match files {
        [one] => one.display().to_string(),
        [one, rest @ ..] => format!("{} and {} more", one.display(), rest.len()),
        [] => "nothing".into(),
    }
}

/// A git command about files, which come after `--` whatever they are called.
fn on(verb: &[&str], files: &[PathBuf]) -> Step {
    let names = files.iter().map(|f| f.to_string_lossy().into_owned());
    // ...and are names, not patterns: a file called `*.txt` is one file.
    let verb = std::iter::once("--literal-pathspecs").chain(verb.iter().copied()).chain(["--"]);
    Step::git(verb.map(str::to_string).chain(names))
}

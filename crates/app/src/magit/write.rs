//! What git is waiting to have written: a commit's message, a tag's, a rebase's
//! list. See `crates/git/src/exec.rs` for how git comes to be waiting.
//!
//! The file is git's own and so is everything in it, template and comments
//! included, and git strips it as it always does. What is added here is what an
//! editor can add: the diff the message is about beside it, the messages written
//! before, and a mark where a subject is too long to be read in a list.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use zemacs_core::{BufferId, BufferKind, Editor, EditorCommand, HlKind, Mode, OverlayEdit, OverlayId, WindowId};
use zemacs_core::frame::Split;
use zemacs_git::{self as git, Desk, Page, Step};

use super::{Magit, Work};

/// Where a subject stops being a good one, and where it is cut by everything
/// that lists it.
const GOOD: usize = 50;
const MOST: usize = 72;

/// How wide a window has to be for the diff to go beside the message rather than
/// under it.
const SIDE_BY_SIDE: usize = 150;

pub struct Writing {
    pub job: u64,
    pub repo: PathBuf,
    pub buffer: BufferId,
    /// The file, or the command waiting for the text when git is on another
    /// machine and cannot be handed one.
    to: To,
    /// The buffer that was here.
    back: BufferId,
    /// The window opened for the diff.
    beside: Option<WindowId>,
    seen: Option<u64>,
    /// The message as it was then, for when the buffer is killed under it.
    said: String,
    marks: Vec<OverlayId>,
    /// `M-p`: what was typed, then the messages before it, newest first.
    older: Vec<String>,
    at: usize,
}

enum To {
    File(PathBuf, Arc<Desk>),
    Command(Work),
}

impl Magit {
    /// git has asked for `path` to be written.
    pub(super) fn begin_writing(&mut self, editor: &mut Editor, job: u64, path: PathBuf) {
        let Some(j) = self.jobs.iter().find(|j| j.id == job) else { return };
        let Some(desk) = j.desk.clone() else { return };
        let (repo, beside) = (j.repo.clone(), about(&j.steps, &path));
        if self.writing.is_some() {
            let _ = desk.answer(false);
            editor.apply(EditorCommand::Message("finish the message you are writing first (C-c C-c, or C-c C-k to give it up)".into()));
            return;
        }
        let text = std::fs::read(&path).map(|t| String::from_utf8_lossy(&t).into_owned()).unwrap_or_default();
        self.open_writing(editor, job, repo, To::File(path, desk), &text, beside);
    }

    /// The same for a repository on another machine, where the message has to be
    /// written before the command is run. True when `work` has been put off.
    pub(super) fn write_here(&mut self, editor: &mut Editor, work: &mut Work) -> bool {
        let Some(Step::Git { argv, stdin: None }) = work.steps.last() else { return false };
        let told = |a: &String| {
            ["-m", "-F", "-C", "--no-edit", "--fixup", "--reuse-message"].iter().any(|t| a.starts_with(t)) || a == "--file=-"
        };
        // ponytail: only a commit. A rebase's list over ssh is taken as git wrote
        // it, and a tag needs its message given; the way up is to run the editor's
        // script on the far side and carry the file back and forth.
        if argv.first().is_none_or(|a| a != "commit") || argv.iter().any(told) {
            return false;
        }
        let amend = argv.iter().any(|a| a == "--amend");
        let old = if amend { git::git(&work.repo, ["log", "-1", "--format=%B"]).unwrap_or_default() } else { Vec::new() };
        let text = format!("{}\n# This will be committed on another machine. Lines like this one are left out.\n", String::from_utf8_lossy(&old).trim_end());
        let beside = about(&work.steps, Path::new("COMMIT_EDITMSG"));
        let (repo, work) = (work.repo.clone(), std::mem::take(work));
        self.open_writing(editor, 0, repo, To::Command(work), &text, beside);
        true
    }

    fn open_writing(&mut self, editor: &mut Editor, job: u64, repo: PathBuf, to: To, text: &str, beside: Option<Page>) {
        let name = match &to {
            To::File(path, _) => path.file_name().map_or("COMMIT_EDITMSG".into(), |n| n.to_string_lossy().into_owned()),
            To::Command(_) => "COMMIT_EDITMSG".into(),
        };
        let list = name == "git-rebase-todo";
        let back = editor.buffer.id;
        let kind = if list { BufferKind::RebaseTodo } else { BufferKind::CommitMessage };
        let buffer = editor.show_named(kind, Some(&name), text);
        editor.buffer.modified = false;
        editor.buffer.cursor = 0;
        editor.apply(EditorCommand::SetMajorMode(if list { "git-rebase-mode" } else { "git-commit-mode" }.into()));
        // Nothing written yet means that writing is what comes next.
        if !list && text.lines().next().is_none_or(str::is_empty) {
            editor.apply(EditorCommand::SetMode(Mode::Insert));
        }
        let mut writing = Writing { job, repo: repo.clone(), buffer, to, back, beside: None, seen: None, said: String::new(), marks: Vec::new(), older: Vec::new(), at: 0 };
        if let Some(page) = beside.filter(|_| editor.settings.commit_diff) {
            let here = editor.frame().current;
            let dir = if editor.viewport_cols >= SIDE_BY_SIDE { Split::Columns } else { Split::Rows };
            if editor.frame().can_split(dir) {
                let mode = editor.mode;
                editor.apply(EditorCommand::SplitWindow(dir));
                writing.beside = Some(editor.frame().current);
                let i = self.place(editor, &repo, Some(page));
                self.read(i);
                editor.apply(EditorCommand::FocusWindow(here));
                editor.apply(EditorCommand::SetMode(mode));
                self.live = buffer;
            }
        }
        self.writing = Some(writing);
        let what = if list { "rebases" } else { "finishes" };
        editor.apply(EditorCommand::Status(format!("C-c C-c {what}, C-c C-k gives up")));
    }

    /// `C-c C-c`, or `C-c C-k` when `ready` is false.
    pub(super) fn finish_writing(&mut self, editor: &mut Editor, ready: bool) -> Result<()> {
        let w = self.writing.as_ref().context("no message is being written")?;
        let buffer = editor.buffer_by_id(w.buffer).context("the message is gone")?;
        let text = buffer.text.to_string();
        let message = buffer.kind == BufferKind::CommitMessage;
        if let (true, To::File(path, _)) = (ready, &w.to) {
            std::fs::write(path, &text).with_context(|| format!("writing {}", path.display()))?;
        }
        if message {
            // Kept whether or not it is used: a hook that refuses the commit
            // must not cost anybody the message.
            self.keep_draft(message_in(&text));
        }
        let w = self.writing.take().expect("looked at above");
        self.close_writing(editor, &w);
        match w.to {
            To::File(_, desk) => {
                desk.answer(ready)?;
                if !ready {
                    if let Some(job) = self.jobs.iter_mut().find(|j| j.id == w.job) {
                        job.given_up = true;
                    }
                }
                let job = w.job;
                self.settle(editor, |m, _| {
                    m.writing.is_some() || !(m.jobs.iter().any(|j| j.id == job) || m.views.iter().any(super::View::is_behind))
                });
            }
            To::Command(mut work) if ready => {
                let message = message_in(&text);
                if message.is_empty() {
                    bail!("no commit without a message");
                }
                if let Some(Step::Git { argv, stdin }) = work.steps.last_mut() {
                    argv.push("--file=-".into());
                    *stdin = Some(message);
                }
                self.launch(editor, work);
            }
            To::Command(_) => editor.apply(EditorCommand::Message("given up".into())),
        }
        Ok(())
    }

    /// The command that wanted a message has ended without waiting for it.
    pub(super) fn stop_writing(&mut self, editor: &mut Editor, job: u64) {
        if let Some(w) = self.writing.take_if(|w| w.job == job && matches!(w.to, To::File(..))) {
            self.close_writing(editor, &w);
        }
    }

    /// For `M-p` in the next message.
    fn keep_draft(&mut self, said: String) {
        if !said.is_empty() && self.drafts.last() != Some(&said) {
            self.drafts.push(said);
        }
    }

    /// Put the windows back as they were.
    fn close_writing(&mut self, editor: &mut Editor, w: &Writing) {
        if let Some(id) = w.beside.filter(|&id| editor.frame().window(id).is_some()) {
            let here = editor.frame().current;
            editor.apply(EditorCommand::FocusWindow(id));
            editor.apply(EditorCommand::CloseWindow);
            editor.apply(EditorCommand::FocusWindow(here));
        }
        if editor.buffer.id == w.buffer && editor.buffer_by_id(w.back).is_some() {
            editor.switch_buffer_id(w.back);
        }
        if let Some(at) = editor.buffer_ids().iter().position(|&b| b == w.buffer) {
            editor.kill_buffer(at);
        }
        editor.apply(EditorCommand::SetMode(editor.buffer.kind.mode()));
    }

    /// Once a frame while a message is being written: a killed buffer is a no,
    /// and the marks follow the text.
    pub(super) fn watch_writing(&mut self, editor: &mut Editor) {
        let Some(w) = &mut self.writing else { return };
        let Some(b) = editor.buffer_by_id(w.buffer) else {
            let mut w = self.writing.take().expect("matched above");
            self.keep_draft(std::mem::take(&mut w.said));
            if let To::File(_, desk) = &w.to {
                let _ = desk.answer(false);
            }
            if let Some(job) = self.jobs.iter_mut().find(|j| j.id == w.job) {
                job.given_up = true;
            }
            self.close_writing(editor, &w);
            return;
        };
        if b.kind != BufferKind::CommitMessage || w.seen == Some(b.change_count()) {
            return;
        }
        w.seen = Some(b.change_count());
        let text = b.text.to_string();
        w.said = message_in(&text);
        let marks = marks(&text);
        editor.dress_page(w.buffer, super::look::message(&text));
        for id in std::mem::take(&mut w.marks) {
            editor.apply(EditorCommand::Overlay(OverlayEdit::Delete(id)));
        }
        let buffer = w.buffer;
        for (start, end, face) in marks {
            let id = editor.make_overlay_in(buffer, start, end);
            editor.apply(EditorCommand::Overlay(OverlayEdit::Face(id, Some(face))));
            w.marks.push(id);
        }
    }

    /// `M-p` and `M-n`: the messages before this one, in its place.
    pub(super) fn other_message(&mut self, editor: &mut Editor, by: isize) -> Result<()> {
        let w = self.writing.as_mut().filter(|w| w.buffer == editor.buffer.id).context("no message is being written")?;
        let text = editor.buffer.text.to_string();
        let typed = message_in(&text);
        if w.older.is_empty() {
            let log = git::git(&w.repo, ["log", "-n", "50", "--format=%B%x00"]).unwrap_or_default();
            let log = String::from_utf8_lossy(&log).into_owned();
            w.older.push(typed.clone());
            let all = self.drafts.iter().rev().map(String::as_str).chain(log.split('\0').map(str::trim));
            for m in all.filter(|m| !m.is_empty() && *m != typed) {
                if !w.older.iter().any(|o| o == m) {
                    w.older.push(m.to_string());
                }
            }
        }
        // What has been changed since is what coming back finds.
        w.older[w.at] = typed;
        let next = w.at.checked_add_signed(by).filter(|&n| n < w.older.len());
        w.at = next.context(if by > 0 { "no older message" } else { "this is the one you were writing" })?;
        let head = head_of(&text);
        let mut message = w.older[w.at].clone();
        message.push('\n');
        editor.apply(EditorCommand::Checkpoint);
        editor.apply(EditorCommand::DeleteRange(0, text[..head].chars().count()));
        editor.buffer.cursor = 0;
        editor.apply(EditorCommand::InsertText(message));
        editor.buffer.cursor = 0;
        editor.ensure_cursor_visible();
        Ok(())
    }
}

/// The diff a message is about, by the command that asked for it.
fn about(steps: &[Step], path: &Path) -> Option<Page> {
    if path.file_name().is_none_or(|n| n != "COMMIT_EDITMSG" && n != "MERGE_MSG") {
        return None;
    }
    let argv = steps.iter().rev().find_map(|s| match s {
        Step::Git { argv, .. } => Some(argv),
        Step::Trash(_) => None,
    })?;
    let has = |long: &str| argv.iter().any(|a| a == long);
    let diff = |range: &[&str]| Page::Diff { range: range.iter().map(|s| s.to_string()).collect(), args: vec![], files: vec![] };
    Some(match argv.iter().find(|a| ["commit", "rebase", "merge", "cherry-pick", "revert"].contains(&a.as_str()))?.as_str() {
        // Only the message is being changed, and nothing goes in.
        "commit" if has("--amend") && has("--only") => Page::Commit { rev: "HEAD".into(), args: vec![], files: vec![] },
        "commit" if has("--amend") => diff(&["--cached", "HEAD~1"]),
        "commit" if has("--all") || has("-a") => diff(&["HEAD"]),
        // A step of a rebase that stops for its words has made the commit.
        "rebase" if !has("--continue") => diff(&["--cached", "HEAD~1"]),
        _ => diff(&["--cached"]),
    })
}

/// Where git's own part of a message file begins, in bytes: its first comment.
fn head_of(text: &str) -> usize {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.starts_with('#') {
            return at;
        }
        at += line.len();
    }
    at
}

/// The message in such a file.
fn message_in(text: &str) -> String {
    let kept: Vec<&str> = text.split("# ------------------------ >8").next().unwrap_or("").lines().filter(|l| !l.starts_with('#')).collect();
    kept.join("\n").trim().to_string()
}

/// What to colour in a message, in characters: a subject past where it is cut, and a
/// second line that ought to be empty.
fn marks(text: &str) -> Vec<(usize, usize, HlKind)> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut subject = None;
    for (n, line) in text.split('\n').enumerate() {
        let len = line.chars().count();
        if line.starts_with('#') {
            // git's own, which `look::message` draws.
        } else if subject.is_none() && len > 0 {
            subject = Some(n);
            if len > GOOD {
                out.push((at + GOOD, at + len.min(MOST), HlKind::Warning));
            }
            if len > MOST {
                out.push((at + MOST, at + len, HlKind::Error));
            }
        } else if subject.is_some_and(|s| s + 1 == n) && len > 0 {
            out.push((at, at + len, HlKind::Warning));
        }
        at += len + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_subject_is_marked_past_fifty_and_again_past_seventy_two() {
        let text = format!("{}\nsecond\n\nbody\n# git's\n", "é".repeat(80));
        let m = marks(&text);
        assert_eq!(m[0], (50, 72, HlKind::Warning));
        assert_eq!(m[1], (72, 80, HlKind::Error));
        assert_eq!(m[2], (81, 87, HlKind::Warning), "the line under a subject is meant to be empty");
        assert_eq!(m.len(), 3, "git's own lines are drawn as a page and not marked");
    }

    #[test]
    fn the_message_is_what_is_above_gits_part() {
        let text = "\nAdd the thing\n\nfix #42 too\n\n# On branch main\n#\tM  a.rs\n";
        assert_eq!(message_in(text), "Add the thing\n\nfix #42 too");
        assert_eq!(&text[head_of(text)..][..11], "# On branch");
        assert_eq!(message_in("\n# nothing\n#\n"), "");
    }

    #[test]
    fn the_diff_beside_a_message_is_of_what_it_will_describe() {
        let page = |argv: &[&str]| about(&[Step::git(argv.iter().copied())], Path::new("/r/.git/COMMIT_EDITMSG"));
        let range = |argv: &[&str]| match page(argv) {
            Some(Page::Diff { range, .. }) => range.join(" "),
            other => format!("{other:?}"),
        };
        assert_eq!(range(&["commit"]), "--cached");
        assert_eq!(range(&["commit", "--amend"]), "--cached HEAD~1");
        assert_eq!(range(&["commit", "--all"]), "HEAD");
        assert!(matches!(page(&["commit", "--amend", "--only"]), Some(Page::Commit { .. })));
        assert_eq!(about(&[Step::git(["tag", "-a", "v1"])], Path::new("/r/.git/TAG_EDITMSG")), None);
    }
}

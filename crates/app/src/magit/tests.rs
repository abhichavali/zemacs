//! The status buffer driven as keys drive it, against real repositories: what
//! `s`, `u`, `x` and `-` do to a section, a file, a hunk and some lines, and
//! that the cursor and what is folded survive it.

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use zemacs_core::{BufferKind, Editor, EditorCommand, Mode};

use super::*;

struct Repo {
    dir: PathBuf,
    magit: Magit,
    editor: Editor,
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Repo {
    /// A repository with one commit of `files`, and its status on screen.
    fn new(name: &str, files: &[(&str, &str)]) -> Repo {
        let dir = std::env::temp_dir().join(format!("zemacs-magit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let r = Repo { dir, magit: Magit::default(), editor: Editor::default() };
        r.git(&["init", "-q", "-b", "main"]);
        for (k, v) in [("user.name", "T"), ("user.email", "t@example.com"), ("commit.gpgsign", "false")] {
            r.git(&["config", k, v]);
        }
        for (path, text) in files {
            r.write(path, text);
        }
        r.git(&["add", "-A"]);
        r.git(&["commit", "-q", "--allow-empty", "-m", "first"]);
        r
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git").current_dir(&self.dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn write(&self, path: &str, text: &str) {
        std::fs::write(self.dir.join(path), text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.dir.join(path)).unwrap()
    }

    fn run(&mut self, verb: &str) {
        self.magit.run(&mut self.editor, verb);
        self.wait();
    }

    /// Everything asked for has been answered.
    fn wait(&mut self) {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            self.magit.poll(&mut self.editor);
            let busy = self.magit.jobs.iter().any(|j| self.magit.writing.as_ref().is_none_or(|w| w.job != j.id));
            if !busy && !self.magit.views.iter().any(View::is_behind) && self.magit.waiting.is_empty() {
                return;
            }
            assert!(Instant::now() < until, "git never finished");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn status(&mut self) {
        let dir = self.dir.display().to_string();
        self.run(&format!("status\u{1f}{dir}"));
    }

    fn text(&self) -> String {
        self.editor.buffer.text.to_string()
    }

    /// Put the cursor on the first line containing `what`.
    fn on(&mut self, what: &str) {
        let text = self.text();
        let row = text.lines().position(|l| l.contains(what)).unwrap_or_else(|| panic!("no {what:?} in:\n{text}"));
        self.editor.buffer.cursor = self.editor.buffer.line_start(row);
    }

    fn line(&self) -> String {
        self.text().lines().nth(self.editor.buffer.cursor_line_col().0).unwrap_or("").to_string()
    }

    fn select(&mut self, from: &str, to: &str) {
        self.on(from);
        self.editor.apply(EditorCommand::SetMode(Mode::VisualLine));
        self.on(to);
    }

    /// Answer the question on screen with `y`.
    fn yes(&mut self) -> String {
        let work = self.magit.asked.clone().expect("a question");
        let question = work.question().unwrap();
        self.magit.run_confirmed(&mut self.editor, "go");
        self.wait();
        question
    }

    fn staged(&self) -> String {
        self.git(&["diff", "--cached"])
    }
}

const TEN: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13\n14\n15\n16\n17\n18\n19\n20\n";

fn edited() -> String {
    TEN.replace("2\n3\n", "2\ntwo and a half\n3\n").replace("18\n", "eighteen\n")
}

#[test]
fn a_file_stages_whole_and_a_hunk_alone() {
    let mut r = Repo::new("stage", &[("a.txt", TEN), ("b.txt", "b\n")]);
    r.write("a.txt", &edited());
    r.write("b.txt", "bee\n");
    r.status();
    assert_eq!(r.editor.buffer.kind, BufferKind::Magit);
    r.on("b.txt");
    r.run("stage");
    assert_eq!(r.git(&["diff", "--cached", "--name-only"]), "b.txt\n");
    r.on("a.txt");
    r.run("toggle");
    r.on("eighteen");
    r.run("stage");
    assert!(r.staged().contains("+eighteen") && !r.staged().contains("half"), "{}", r.staged());
    r.on("a.txt  +1 −1");
    r.run("toggle");
    r.on("eighteen");
    r.run("unstage");
    assert!(!r.staged().contains("eighteen"));
}

#[test]
fn a_selection_stages_the_lines_in_it_and_several_files_together() {
    let mut r = Repo::new("lines", &[("a.txt", "one\n"), ("b.txt", "b\n"), ("c.txt", "c\n")]);
    r.write("a.txt", "one\ntwo\nthree\nfour\n");
    r.write("b.txt", "bee\n");
    r.write("c.txt", "sea\n");
    r.status();
    r.on("a.txt");
    r.run("toggle");
    r.select("+two", "+three");
    r.run("stage");
    assert!(r.staged().contains("+three") && !r.staged().contains("+four"), "{}", r.staged());
    assert_eq!(r.editor.mode, Mode::Magit, "what was selected is gone, and so is the selection");
    r.git(&["reset", "-q"]);
    r.run("refresh");
    r.on("a.txt");
    r.run("toggle");
    r.select("b.txt", "c.txt");
    r.run("stage");
    assert_eq!(r.git(&["diff", "--cached", "--name-only"]), "b.txt\nc.txt\n");
}

#[test]
fn a_whole_section_stages_and_unstages() {
    let mut r = Repo::new("section", &[("a.txt", "a\n"), ("b.txt", "b\n")]);
    r.write("a.txt", "1\n");
    r.write("b.txt", "2\n");
    r.write("new.txt", "n\n");
    r.status();
    r.on("Unstaged");
    r.run("stage");
    assert_eq!(r.git(&["diff", "--cached", "--name-only"]), "a.txt\nb.txt\n");
    r.on("Untracked");
    r.run("stage");
    assert_eq!(r.git(&["diff", "--cached", "--name-only"]), "a.txt\nb.txt\nnew.txt\n");
    r.on("Staged");
    r.run("unstage");
    assert_eq!(r.staged(), "");
}

#[test]
fn discarding_asks_and_then_puts_the_file_back() {
    let mut r = Repo::new("discard", &[("a.txt", TEN), ("b.txt", "b\n")]);
    r.write("a.txt", &edited());
    r.write("b.txt", "bee\n");
    r.git(&["add", "b.txt"]);
    r.status();
    r.on("a.txt");
    r.run("toggle");
    r.on("eighteen");
    r.run("discard");
    assert_eq!(r.read("a.txt"), edited(), "nothing is lost before the answer");
    assert_eq!(r.yes(), "Discard a hunk of a.txt?");
    assert!(!r.read("a.txt").contains("eighteen") && r.read("a.txt").contains("half"));
    // Staged: out of the index and out of the tree.
    r.on("b.txt");
    r.run("discard");
    r.yes();
    assert_eq!((r.read("b.txt").as_str(), r.staged().as_str()), ("b\n", ""));
}

#[test]
fn a_staged_change_beside_others_goes_from_both_places_or_from_neither() {
    // What is not staged is on the same line, so the file cannot take the staged
    // half back out: nothing may go from the index either.
    let mut r = Repo::new("both", &[("a.txt", "a\n"), ("b.txt", TEN)]);
    r.write("a.txt", "b\n");
    r.git(&["add", "a.txt"]);
    r.write("a.txt", "c\n");
    r.status();
    r.on("Staged");
    r.run("discard");
    r.yes();
    assert_eq!(r.read("a.txt"), "c\n");
    assert_eq!(r.git(&["show", ":a.txt"]).trim(), "b", "still staged: {}", r.editor.status);

    // And elsewhere in the file: the staged half goes, the other stays.
    r.git(&["reset", "-q", "--hard"]);
    r.write("b.txt", &TEN.replacen("2\n", "second\n", 1));
    r.git(&["add", "b.txt"]);
    let both = r.read("b.txt") + "another\n";
    r.write("b.txt", &both);
    r.status();
    r.on("Staged");
    r.run("discard");
    r.yes();
    assert_eq!(r.staged(), "");
    assert_eq!(r.read("b.txt"), format!("{TEN}another\n"));
}

#[test]
fn a_change_in_a_commit_can_be_reversed_in_the_working_tree() {
    let mut r = Repo::new("reverse", &[("a.txt", TEN)]);
    r.write("a.txt", &edited());
    r.git(&["commit", "-qam", "second"]);
    r.status();
    r.run("show\u{1f}revision\u{1f}HEAD");
    r.on("eighteen");
    r.run("reverse");
    r.yes();
    assert!(!r.read("a.txt").contains("eighteen") && r.read("a.txt").contains("half"));
    assert_eq!(r.staged(), "", "in the working tree and nowhere else");
    r.run("show\u{1f}revision\u{1f}HEAD");
    r.on("eighteen");
    r.run("apply");
    assert_eq!(r.read("a.txt"), edited());
}

#[test]
fn what_is_open_stays_open_and_the_cursor_stays_on_its_line() {
    let mut r = Repo::new("keep", &[("a.txt", TEN), ("b.txt", "b\n")]);
    r.write("a.txt", &edited());
    r.write("b.txt", "bee\n");
    r.status();
    r.on("a.txt");
    r.run("toggle");
    r.on("+eighteen");
    r.write("0-new.txt", "a file above them all\n");
    r.run("refresh");
    assert!(r.text().contains("0-new.txt"));
    assert!(r.line().contains("+eighteen"), "{}", r.line());
    // Closing the file from inside it goes to the file's own line.
    r.on("@@ -15");
    r.run("up");
    r.run("toggle");
    assert!(r.line().contains("a.txt") && !r.text().contains("eighteen"), "{}", r.line());
}

#[test]
fn a_commit_is_written_in_a_buffer_and_its_message_can_be_had_back() {
    let mut r = Repo::new("commit", &[("a.txt", "a\n")]);
    r.write("a.txt", "b\n");
    r.git(&["add", "a.txt"]);
    r.status();
    let status = r.editor.buffer.id;
    let begin = |r: &mut Repo| {
        r.run("run\u{1f}\u{1f}commit");
        let until = Instant::now() + Duration::from_secs(20);
        while r.magit.writing.is_none() {
            assert!(Instant::now() < until, "{}", r.editor.status);
            r.magit.poll(&mut r.editor);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    begin(&mut r);
    assert_eq!(r.editor.buffer.kind, BufferKind::CommitMessage);
    assert_eq!(r.editor.mode, Mode::Insert);
    r.editor.apply(EditorCommand::InsertText("Better a\n".into()));
    r.run("commit-cancel");
    assert_eq!(r.git(&["log", "--format=%s"]), "first\n");
    assert_eq!(r.editor.buffer.id, status, "back where it was asked for");
    begin(&mut r);
    r.run("message-older");
    assert!(r.text().starts_with("Better a\n"), "{}", r.text());
    r.run("commit-finish");
    assert_eq!(r.git(&["log", "--format=%s"]), "Better a\nfirst\n");
    assert!(!r.text().contains("Staged"), "{}", r.text());
}

#[test]
fn nothing_that_loses_work_runs_without_a_question() {
    let mut r = Repo::new("ask", &[("a.txt", "a\n")]);
    r.write("a.txt", "b\n");
    r.status();
    for argv in ["reset\u{1f}--hard", "checkout\u{1f}--\u{1f}a.txt", "clean\u{1f}-fd", "stash\u{1f}clear"] {
        r.run(&format!("run\u{1f}\u{1f}{argv}"));
        assert!(r.magit.asked.take().is_some(), "{argv:?} was not asked about");
    }
    r.run("go");
    assert_eq!(r.read("a.txt"), "b\n");
    r.run("run\u{1f}\u{1f}branch\u{1f}\u{1e}--delete");
    assert!(r.editor.status.contains("not a name"), "{}", r.editor.status);
}

#[test]
fn the_line_of_a_diff_is_the_line_of_the_file() {
    let hunk = "@@ -10,4 +12,5 @@ fn a\n ctx\n-old\n+new\n+newer\n ctx\n";
    assert_eq!(line_in(hunk, 1), (12, false));
    assert_eq!(line_in(hunk, 2), (11, true));
    assert_eq!(line_in(hunk, 4), (14, false));
    assert_eq!(line_in(hunk, 5), (15, false));
    assert_eq!(line_in(hunk, 0), (11, true), "its heading is its first change");
}

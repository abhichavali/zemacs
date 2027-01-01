//! The marks beside changed lines, from a real repository to the buffer: when
//! git is asked, that a late answer lands on the right lines, and that an index
//! moved from outside is noticed. Against real git, like `crates/git`'s tests.

use super::*;
use crate::git_gutter::Gutter;
use zemacs_core::HunkKind::{self, *};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").current_dir(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A repository of one committed file, open in an editor.
fn repo(name: &str, body: &str) -> (PathBuf, Editor) {
    let dir = std::env::temp_dir().join(fixture(name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for args in [
        &["init", "-q", "."][..],
        &["config", "user.email", "test@zemacs.invalid"],
        &["config", "user.name", "zemacs test"],
        &["config", "commit.gpgsign", "false"],
    ] {
        git(&dir, args);
    }
    let path = dir.join("a file.txt");
    std::fs::write(&path, body).unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "first"]);
    let mut ed = Editor::new();
    open_file(&mut ed, &path, &resolve_init_path(), &mut Remote::default());
    (dir, ed)
}

fn marks(ed: &Editor) -> Vec<(HunkKind, usize)> {
    ed.buffer.git.hunks.iter().map(|h| (h.kind, h.lines(&ed.buffer.text).0)).collect()
}

/// Turn the loop over until `done`, which is what the app does with a park
/// where this has a sleep.
fn turn(gutter: &mut Gutter, ed: &mut Editor, what: &str, done: impl Fn(&Editor) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ed) {
        assert!(Instant::now() < deadline, "never saw {what}: {:?} {:?}", marks(ed), ed.status);
        gutter.poll(ed);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn insert(ed: &mut Editor, at: usize, text: &str) {
    ed.apply(EditorCommand::MoveTo(at));
    ed.apply(EditorCommand::InsertText(text.into()));
}

#[test]
fn unsaved_edits_are_marked_and_an_answer_that_comes_late_is_moved_to_its_lines() {
    let (dir, mut ed) = repo("gutter_late", "one\ntwo\nthree\nfour\n");
    let mut gutter = Gutter::default();
    insert(&mut ed, 8, "new\n");
    // Asked at once on first sight, about the text as it is now...
    gutter.poll(&mut ed);
    assert!(marks(&ed).is_empty(), "nothing waits for git here");
    // ...and before the answer is taken in, a line is opened above.
    insert(&mut ed, 0, "\n");
    std::thread::sleep(Duration::from_millis(300));
    gutter.poll(&mut ed);
    assert_eq!(marks(&ed), [(Added, 3)], "the answer was about line 2");
    // The next one, once the typing has settled, has the new line as well.
    turn(&mut gutter, &mut ed, "both", |ed| marks(ed) == [(Added, 0), (Added, 3)]);
    assert!(ed.buffer.modified, "and nothing was saved to find out");

    ed.settings.git_gutter = false;
    gutter.poll(&mut ed);
    assert!(marks(&ed).is_empty(), "turned off, they go at once");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_settled_buffer_asks_git_nothing_and_sets_no_timer() {
    let (dir, mut ed) = repo("gutter_idle", "one\n");
    let mut gutter = Gutter::default();
    insert(&mut ed, 0, "zero\n");
    turn(&mut gutter, &mut ed, "the mark", |ed| !marks(ed).is_empty());
    gutter.poll(&mut ed);
    assert_eq!(gutter.park(), None);
    gutter.check_indexes();
    gutter.poll(&mut ed);
    assert_eq!(gutter.park(), None, "an index that has not moved is not a question");

    insert(&mut ed, 0, "x");
    gutter.poll(&mut ed);
    assert!(gutter.park().is_some_and(|d| d > Duration::ZERO), "typing sets one");
    let _ = std::fs::remove_dir_all(dir);
}

/// The branch on the modeline, and that one made and switched to in one go, which
/// leaves the index as it was, is noticed.
#[test]
fn a_file_knows_the_branch_it_is_on() {
    let (dir, mut ed) = repo("gutter_branch", "one\n");
    git(&dir, &["checkout", "-qb", "first/one"]);
    let mut gutter = Gutter::default();
    let on = |name: &'static str| move |ed: &Editor| ed.buffer.git.branch.as_deref() == Some(name);
    turn(&mut gutter, &mut ed, "the branch", on("first/one"));
    std::thread::sleep(Duration::from_millis(20)); // a file's time is its version
    git(&dir, &["checkout", "-qb", "second"]);
    gutter.check_indexes();
    turn(&mut gutter, &mut ed, "the other one", on("second"));
    git(&dir, &["checkout", "-q", "--detach"]);
    gutter.check_indexes();
    let commit = git(&dir, &["rev-parse", "HEAD"])[..7].to_string();
    turn(&mut gutter, &mut ed, "no branch at all", move |ed| ed.buffer.git.branch.as_deref() == Some(&*commit));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn staging_the_hunk_at_point_puts_that_one_in_the_index_and_takes_its_mark() {
    let (dir, mut ed) = repo("gutter_stage", "one\ntwo\nthree\nfour\nfive\nsix\n");
    let mut gutter = Gutter::default();
    insert(&mut ed, 0, "zero\n");
    let end = ed.buffer.text.len_chars();
    insert(&mut ed, end, "seven\n");
    turn(&mut gutter, &mut ed, "two marks", |ed| marks(ed).len() == 2);

    ed.apply(EditorCommand::MoveTo(0));
    gutter.stage(&mut ed);
    turn(&mut gutter, &mut ed, "one mark left", |ed| marks(ed) == [(Added, 7)]);
    assert_eq!(ed.status, "staged the hunk at line 1");
    assert_eq!(git(&dir, &["show", ":a file.txt"]), "zero\none\ntwo\nthree\nfour\nfive\nsix\n");
    assert_eq!(std::fs::read_to_string(dir.join("a file.txt")).unwrap(), "one\ntwo\nthree\nfour\nfive\nsix\n");

    // Nothing on this line any more, and it says so.
    gutter.stage(&mut ed);
    turn(&mut gutter, &mut ed, "a refusal", |ed| ed.status.contains("no change on this line"));

    // The index moved by somebody else, noticed by the sweep...
    git(&dir, &["reset", "-q"]);
    gutter.check_indexes();
    turn(&mut gutter, &mut ed, "both again", |ed| marks(ed).len() == 2);
    // ...which looks once per change, so it may not be put off by a question
    // that is already out.
    gutter.check_indexes();
    insert(&mut ed, 0, "x");
    std::thread::sleep(Duration::from_millis(150));
    gutter.poll(&mut ed);
    gutter.poll(&mut ed);
    std::fs::write(dir.join("a file.txt"), ed.buffer.text.to_string()).unwrap();
    git(&dir, &["add", "-A"]);
    gutter.check_indexes();
    turn(&mut gutter, &mut ed, "no marks", |ed| marks(ed).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_outside_a_repository_or_on_another_host_is_left_alone() {
    let path = scratch("no-repo.txt", "one\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &path, &resolve_init_path(), &mut Remote::default());
    let mut gutter = Gutter::default();
    insert(&mut ed, 0, "x");
    gutter.stage(&mut ed);
    turn(&mut gutter, &mut ed, "an answer", |ed| ed.status.contains("not in a repository"));
    assert!(marks(&ed).is_empty() && gutter.watched().is_empty() && ed.buffer.git.branch.is_none());

    ed.buffer.path = Some("/ssh:host:/tmp/a.txt".into());
    gutter.stage(&mut ed);
    assert_eq!(ed.status, "git: no git marks over ssh");
    gutter.poll(&mut ed);
    assert_eq!(gutter.park(), None);
    let _ = std::fs::remove_file(path);
}

#[test]
fn blame_waits_for_the_cursor_to_rest_and_goes_when_it_leaves() {
    let (dir, mut ed) = repo("gutter_blame", "one\ntwo\n");
    ed.settings.inline_blame = true;
    let mut gutter = Gutter::default();
    gutter.poll(&mut ed);
    assert!(gutter.park().is_some(), "due once the cursor has rested");
    turn(&mut gutter, &mut ed, "a blame", |ed| ed.buffer.git.blame.is_some());
    let (at, text) = ed.buffer.git.blame.clone().unwrap();
    assert_eq!((at, text.as_str()), (0, "zemacs test, just now \u{b7} first"));

    ed.apply(EditorCommand::MoveTo(4));
    gutter.poll(&mut ed);
    assert_eq!(ed.buffer.git.blame, None, "it named the line above");
    insert(&mut ed, 4, "new ");
    turn(&mut gutter, &mut ed, "the edited line's", |ed| {
        ed.buffer.git.blame.as_ref().is_some_and(|(at, t)| *at == 4 && t == "Not committed yet")
    });
    let _ = std::fs::remove_dir_all(dir);
}

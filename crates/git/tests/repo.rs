//! Integration tests. Every one of these builds a real repository in a
//! temporary directory and drives the public API against it — nothing is
//! mocked, because the exact behaviour of the `git` binary *is* what this crate
//! is. `user.email`/`user.name` are set locally so the suite passes on a
//! machine with no global git identity, and a push runs against a local bare
//! repository used as `origin`, so nothing here touches the network.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

use zemacs_git::{pages, Desk, FileDiff, Open, Page, Ran, Side, Step, Tree};

// --------------------------------------------- what magit does with a diff

fn raw(repo: &Path, path: &Path, staged: bool) -> anyhow::Result<String> {
    let mut args = vec!["diff"];
    args.extend(staged.then_some("--cached"));
    args.extend(["--", path.to_str().unwrap()]);
    Ok(git(repo, &args))
}

fn file_diff(repo: &Path, path: &Path, side: Side) -> anyhow::Result<FileDiff> {
    let text = raw(repo, path, side == Side::Staged)?;
    Ok(zemacs_git::diff::parse(&text, side).pop().unwrap_or_default())
}

fn run(repo: &Path, step: Step) -> Ran {
    zemacs_git::exec::step(repo, &step, None, &AtomicU32::new(0), |_| {})
}

fn applied(repo: &Path, flags: &[&str], patch: String) -> anyhow::Result<()> {
    let ran = run(repo, Step::apply(flags, patch));
    anyhow::ensure!(ran.ok(), "{}", ran.out);
    Ok(())
}

fn stage_hunk(repo: &Path, d: &FileDiff, hunk: usize) -> anyhow::Result<()> {
    applied(repo, &["--cached"], d.patch(hunk).unwrap())
}

fn unstage_hunk(repo: &Path, d: &FileDiff, hunk: usize) -> anyhow::Result<()> {
    applied(repo, &["--cached", "-R"], d.patch(hunk).unwrap())
}

fn discard_hunk(repo: &Path, d: &FileDiff, hunk: usize) -> anyhow::Result<()> {
    applied(repo, &["-R"], d.patch(hunk).unwrap())
}

fn stage_lines(repo: &Path, d: &FileDiff, hunk: usize, lines: &[usize]) -> anyhow::Result<()> {
    applied(repo, &["--cached"], d.partial(hunk, lines, false)?)
}

fn unstage_lines(repo: &Path, d: &FileDiff, hunk: usize, lines: &[usize]) -> anyhow::Result<()> {
    applied(repo, &["--cached", "-R"], d.partial(hunk, lines, true)?)
}

fn discard_lines(repo: &Path, d: &FileDiff, hunk: usize, lines: &[usize]) -> anyhow::Result<()> {
    applied(repo, &["-R"], d.partial(hunk, lines, true)?)
}

/// A page as text, everything in it that starts open, open.
fn page(repo: &Path, page: Page) -> (Tree, Vec<String>, Vec<&'static str>) {
    let loaded = pages::load(repo, &page).unwrap();
    let text = drawn(&loaded.tree, &Open::new());
    (loaded.tree, text, loaded.context)
}

fn drawn(tree: &Tree, open: &Open) -> Vec<String> {
    let line = |l: &zemacs_git::Line| l.cells.iter().map(|c| c.text.as_str()).collect::<String>().trim_end().to_string();
    tree.lines(open).iter().map(line).collect()
}

/// Two commits on `main`, a clone's worth of `origin`, and one commit on `topic`
/// that touches the same line.
fn forked(tag: &str) -> Temp {
    let repo = init(tag);
    write(repo.path(), "a.txt", "one\ntwo\n");
    commit_all(repo.path(), "first");
    git(repo.path(), &["checkout", "-q", "-b", "topic"]);
    write(repo.path(), "a.txt", "one\nTOPIC\n");
    commit_all(repo.path(), "on topic");
    git(repo.path(), &["checkout", "-q", "main"]);
    write(repo.path(), "a.txt", "one\nMAIN\n");
    commit_all(repo.path(), "on main");
    repo
}

// ------------------------------------------------------------- scaffolding

// ------------------------------------------------------------- scaffolding

/// Nothing here can run without the `git` binary, and a machine that has not
/// got one has nothing to fail about — so the interactive tests return instead
/// of exploding.
fn no_git() -> bool {
    Command::new("git").arg("--version").output().is_err()
}

/// A temp directory that deletes itself. Not worth a dependency.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "zemacs-git-{}-{}-{tag}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Temp(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "setup `git {}` failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// For setup steps that are *expected* to fail, like a conflicting merge.
fn git_try(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
        .status
        .success()
}

fn init(tag: &str) -> Temp {
    let temp = Temp::new(tag);
    let dir = temp.path();
    git(dir, &["init", "-q", "."]);
    // `symbolic-ref` rather than `init -b main`: works on every git version,
    // and pins the branch name so assertions do not depend on the machine's
    // `init.defaultBranch`.
    git(dir, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(dir, &["config", "user.email", "test@zemacs.invalid"]);
    git(dir, &["config", "user.name", "zemacs test"]);
    // A global `commit.gpgsign = true` would otherwise break every commit here.
    git(dir, &["config", "commit.gpgsign", "false"]);
    // Deterministic unicode filenames regardless of the filesystem's
    // normalisation (HFS+ hands back NFD, APFS hands back what you wrote).
    git(dir, &["config", "core.precomposeunicode", "true"]);
    temp
}

fn write(repo: &Path, rel: &str, body: &str) {
    let path = repo.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

fn commit_all(repo: &Path, message: &str) {
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-qm", message]);
}

fn canon(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap()
}

// ------------------------------------------------------------------ tests

#[test]
fn repo_root_finds_the_root_and_gives_up_outside_a_repository() {
    let repo = init("root");
    let root = canon(repo.path());
    write(repo.path(), "sub/deep/file.rs", "x\n");

    assert_eq!(
        zemacs_git::repo_root(&repo.path().join("sub/deep")).map(|p| canon(&p)),
        Some(root.clone())
    );
    // A file, not a directory: its parent is used.
    assert_eq!(
        zemacs_git::repo_root(&repo.path().join("sub/deep/file.rs")).map(|p| canon(&p)),
        Some(root)
    );

    let plain = Temp::new("not-a-repo");
    assert_eq!(zemacs_git::repo_root(plain.path()), None);
    // ...and status there is an error, not a panic and not a clean tree.
    let err = zemacs_git::status(plain.path()).unwrap_err().to_string();
    assert!(err.contains("not a git repository"), "{err}");
}

fn read(repo: &Path, rel: &str) -> String {
    fs::read_to_string(repo.join(rel)).unwrap()
}

/// The bytes of a blob git is holding — `":a.txt"` is a.txt as the index has it.
/// The only way to see what a partial stage actually put there, byte for byte,
/// rather than what a diff of it says.
fn blob(repo: &Path, spec: &str) -> String {
    let out = Command::new("git")
        .current_dir(repo)
        .args(["show", spec])
        .output()
        .unwrap();
    assert!(out.status.success(), "git show {spec} failed");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Twenty lines with two far-apart edits: two hunks, because the three lines of
/// context around each never meet.
fn two_hunks(tag: &str) -> Temp {
    let repo = init(tag);
    let base: String = (1..=20).map(|n| format!("line {n}\n")).collect();
    write(repo.path(), "a.txt", &base);
    commit_all(repo.path(), "first");
    let edited = base
        .replace("line 2\n", "LINE TWO\n")
        .replace("line 18\n", "LINE EIGHTEEN\n");
    write(repo.path(), "a.txt", &edited);
    repo
}

/// What a revision prompt completes over: heads, then remotes, then tags, and
/// never `origin/HEAD`, which is a branch already in the list under its name.
#[test]
fn refs_lists_branches_remotes_and_tags_in_that_order() {
    if no_git() {
        return;
    }
    let repo = init("refs");
    write(repo.path(), "a.txt", "a\n");
    commit_all(repo.path(), "first");
    git(repo.path(), &["branch", "feature"]);
    git(repo.path(), &["tag", "v1"]);

    let remote = Temp::new("refs-remote");
    git(remote.path(), &["init", "-q", "--bare", "."]);
    git(repo.path(), &["remote", "add", "origin", remote.path().to_str().unwrap()]);
    git(repo.path(), &["push", "-q", "origin", "main"]);
    git(repo.path(), &["remote", "set-head", "origin", "main"]);

    let refs = zemacs_git::refs(repo.path()).unwrap();
    assert_eq!(refs, ["feature", "main", "origin/main", "v1"], "{refs:?}");

}

// -------------------------------------------------------------------- hunks

#[test]
fn staging_one_hunk_stages_only_that_hunk() {
    if no_git() {
        return;
    }
    let repo = two_hunks("hunk-stage");

    let diff = file_diff(repo.path(), Path::new("a.txt"), Side::Unstaged).unwrap();
    assert_eq!(diff.hunks.len(), 2, "{diff:#?}");
    stage_hunk(repo.path(), &diff, 0).unwrap();

    let staged = raw(repo.path(), Path::new("a.txt"), true).unwrap();
    assert!(staged.contains("+LINE TWO"), "{staged}");
    assert!(!staged.contains("LINE EIGHTEEN"), "{staged}");
    let unstaged = raw(repo.path(), Path::new("a.txt"), false).unwrap();
    assert!(unstaged.contains("+LINE EIGHTEEN"), "{unstaged}");
    assert!(!unstaged.contains("LINE TWO"), "{unstaged}");
    // The working tree kept both edits the whole time.
    assert!(read(repo.path(), "a.txt").contains("LINE TWO"));

    // And back out again, one hunk at a time.
    let diff = file_diff(repo.path(), Path::new("a.txt"), Side::Staged).unwrap();
    assert_eq!(diff.hunks.len(), 1);
    unstage_hunk(repo.path(), &diff, 0).unwrap();
    assert!(zemacs_git::status(repo.path()).unwrap().staged.is_empty());
    assert!(read(repo.path(), "a.txt").contains("LINE TWO"));

}

#[test]
fn discarding_a_hunk_throws_away_only_that_hunk() {
    if no_git() {
        return;
    }
    let repo = two_hunks("hunk-discard");
    let diff = file_diff(repo.path(), Path::new("a.txt"), Side::Unstaged).unwrap();

    discard_hunk(repo.path(), &diff, 1).unwrap();
    let body = read(repo.path(), "a.txt");
    assert!(body.contains("LINE TWO"), "{body}");
    assert!(!body.contains("LINE EIGHTEEN"), "{body}");
    assert!(body.contains("line 18"), "{body}");
}

// ------------------------------------------------------- part of one hunk
//
// Every test below makes the same shape of claim, and it is the only claim
// worth making about a patch rewriter: *exactly* these lines moved to the index
// and *exactly* those did not. `git apply` reports nothing when it stages the
// complement of what was asked for — it is a patch, and it applies — so an
// assertion that the call returned `Ok` would pass for the bug that matters.

/// Just the `+`/`-` lines of a diff, in order: what changed, with nothing about
/// where. The preamble's `---`/`+++` are behind the first `@@` and so are gone
/// before the filter sees them.
fn changes(diff: &str) -> Vec<String> {
    diff.lines()
        .skip_while(|l| !l.starts_with("@@"))
        .filter(|l| l.starts_with('+') || l.starts_with('-'))
        .map(|l| l.to_string())
        .collect()
}

/// Both sides of the index for one file: `(staged, unstaged)`.
fn sides(repo: &Path, rel: &str) -> (Vec<String>, Vec<String>) {
    let path = Path::new(rel);
    (
        changes(&raw(repo, path, true).unwrap()),
        changes(&raw(repo, path, false).unwrap()),
    )
}

/// The body-line numbers of the lines reading `wanted`, in the numbering
/// `Line::at` uses and the staging functions take. Named by their
/// text so a test says which lines it means rather than counting them.
fn at(diff: &zemacs_git::FileDiff, hunk: usize, wanted: &[&str]) -> Vec<usize> {
    let body: Vec<&str> = diff.hunks[hunk].body.lines().collect();
    wanted
        .iter()
        .map(|w| {
            body.iter()
                .position(|line| line == w)
                .unwrap_or_else(|| panic!("no {w:?} in {body:#?}"))
        })
        .collect()
}

/// A repository holding `a.txt` committed as `first` and then edited to
/// `second`, which is one unstaged file with one change to pick lines out of.
fn edited(tag: &str, first: &str, second: &str) -> Temp {
    let repo = init(tag);
    write(repo.path(), "a.txt", first);
    commit_all(repo.path(), "first");
    write(repo.path(), "a.txt", second);
    repo
}

fn unstaged_diff(repo: &Path) -> zemacs_git::FileDiff {
    file_diff(repo, Path::new("a.txt"), Side::Unstaged).unwrap()
}

fn staged_diff(repo: &Path) -> zemacs_git::FileDiff {
    file_diff(repo, Path::new("a.txt"), Side::Staged).unwrap()
}

#[test]
fn staging_some_added_lines_leaves_the_others_unstaged() {
    if no_git() {
        return;
    }
    let repo = edited("part-add", "head\ntail\n", "head\nadd1\nadd2\nadd3\ntail\n");
    let diff = unstaged_diff(repo.path());
    assert_eq!(diff.hunks.len(), 1, "{diff:#?}");

    stage_lines(repo.path(), &diff, 0, &at(&diff, 0, &["+add2"])).unwrap();

    let (staged, unstaged) = sides(repo.path(), "a.txt");
    assert_eq!(staged, ["+add2"]);
    assert_eq!(unstaged, ["+add1", "+add3"]);
    // The working tree never moves: staging copies into the index.
    assert_eq!(read(repo.path(), "a.txt"), "head\nadd1\nadd2\nadd3\ntail\n");
}

#[test]
fn staging_some_removed_lines_leaves_the_others_in_the_index() {
    if no_git() {
        return;
    }
    let repo = edited("part-del", "one\ntwo\nthree\nfour\nfive\n", "one\nfive\n");
    let diff = unstaged_diff(repo.path());

    stage_lines(repo.path(), &diff, 0, &at(&diff, 0, &["-three"])).unwrap();

    // The two deletions nobody picked had to become *context*, not vanish: had
    // they been dropped the patch would still apply and would still be one line
    // shorter than the index it was built against.
    let (staged, unstaged) = sides(repo.path(), "a.txt");
    assert_eq!(staged, ["-three"]);
    assert_eq!(unstaged, ["-two", "-four"]);
}

#[test]
fn staging_part_of_a_mixed_hunk_moves_both_halves_of_the_change() {
    if no_git() {
        return;
    }
    let repo = edited(
        "part-mixed",
        "alpha\nbravo\ncharlie\ndelta\n",
        "ALPHA\nbravo\nCHARLIE\ndelta\n",
    );
    let diff = unstaged_diff(repo.path());

    let lines = at(&diff, 0, &["-charlie", "+CHARLIE"]);
    stage_lines(repo.path(), &diff, 0, &lines).unwrap();

    let (staged, unstaged) = sides(repo.path(), "a.txt");
    assert_eq!(staged, ["-charlie", "+CHARLIE"]);
    assert_eq!(unstaged, ["-alpha", "+ALPHA"]);
}

/// A change on the first and last line of a hunk with no context on either end:
/// the two places an index that counts the `@@` header as a body line, or one
/// that stops a line early, would pick the wrong pair and say nothing about it.
#[test]
fn the_first_and_the_last_line_of_a_hunk_are_the_lines_they_look_like() {
    if no_git() {
        return;
    }
    let repo = edited("part-edges", "one\ntwo\nthree\n", "ONE\ntwo\nTHREE\n");
    let diff = unstaged_diff(repo.path());
    assert_eq!(diff.hunks[0].body.lines().nth(1), Some("-one"), "{diff:#?}");

    stage_lines(repo.path(), &diff, 0, &at(&diff, 0, &["-one", "+ONE"])).unwrap();
    let (staged, unstaged) = sides(repo.path(), "a.txt");
    assert_eq!(staged, ["-one", "+ONE"]);
    assert_eq!(unstaged, ["-three", "+THREE"]);

    // ...and the other end, from scratch, so neither result can be the other's.
    let repo = edited("part-edges-2", "one\ntwo\nthree\n", "ONE\ntwo\nTHREE\n");
    let diff = unstaged_diff(repo.path());
    let last = at(&diff, 0, &["-three", "+THREE"]);
    assert_eq!(*last.last().unwrap(), diff.hunks[0].body.lines().count() - 1);
    stage_lines(repo.path(), &diff, 0, &last).unwrap();
    let (staged, unstaged) = sides(repo.path(), "a.txt");
    assert_eq!(staged, ["-three", "+THREE"]);
    assert_eq!(unstaged, ["-one", "+ONE"]);
}

/// One line and no region is the same call with a one-element slice, which is
/// the gesture `s` makes when nothing is selected.
#[test]
fn staging_one_line_of_a_hunk_stages_that_line_and_no_other() {
    if no_git() {
        return;
    }
    let repo = edited(
        "part-one",
        "keep\ndrop me\nkeep2\n",
        "keep\nadded\nkeep2\nalso added\n",
    );
    let diff = unstaged_diff(repo.path());
    let lines = at(&diff, 0, &["+added"]);
    assert_eq!(lines.len(), 1);
    stage_lines(repo.path(), &diff, 0, &lines).unwrap();

    let (staged, unstaged) = sides(repo.path(), "a.txt");
    assert_eq!(staged, ["+added"]);
    assert_eq!(unstaged, ["-drop me", "+also added"]);
}

/// The half that is easy to get backwards: unstaging reads the *new* side of
/// the patch as the pre-image, so the lines nobody picked swap roles. Get it
/// wrong and this test sees the complement staged, with no error anywhere.
#[test]
fn unstaging_some_lines_takes_out_those_and_leaves_the_rest_staged() {
    if no_git() {
        return;
    }
    let repo = edited("part-unstage", "one\ntwo\nthree\n", "ONE\ntwo\nTHREE\n");
    git(repo.path(), &["add", "-A"]);
    let diff = staged_diff(repo.path());

    let lines = at(&diff, 0, &["-one", "+ONE"]);
    unstage_lines(repo.path(), &diff, 0, &lines).unwrap();

    let (staged, unstaged) = sides(repo.path(), "a.txt");
    assert_eq!(staged, ["-three", "+THREE"], "the other pair stays staged");
    assert_eq!(unstaged, ["-one", "+ONE"], "and this pair came back out");
    // The working tree is untouched by either direction.
    assert_eq!(read(repo.path(), "a.txt"), "ONE\ntwo\nTHREE\n");
}

/// **Destroys work**, and so does the test: the discarded line has to be gone
/// from the file on disk and the one beside it has to still be there.
#[test]
fn discarding_some_lines_reverts_those_and_leaves_the_rest_edited() {
    if no_git() {
        return;
    }
    let repo = edited("part-discard", "one\ntwo\nthree\n", "ONE\ntwo\nTHREE\n");
    let diff = unstaged_diff(repo.path());

    let lines = at(&diff, 0, &["-one", "+ONE"]);
    discard_lines(repo.path(), &diff, 0, &lines).unwrap();

    assert_eq!(read(repo.path(), "a.txt"), "one\ntwo\nTHREE\n");
    assert_eq!(sides(repo.path(), "a.txt").1, ["-three", "+THREE"]);
}

/// A `\ No newline at end of file` describes the line above it. Keep it when
/// that line is dropped and git rejects the patch; drop it when that line stays
/// and the file quietly grows a newline it never had.
#[test]
fn a_file_with_no_final_newline_keeps_not_having_one() {
    if no_git() {
        return;
    }
    let repo = edited("part-nonl", "one\ntwo\nthree", "ONE\ntwo\nTHREE");
    let diff = unstaged_diff(repo.path());
    assert!(
        diff.hunks[0].body.contains("\\ No newline at end of file"),
        "{diff:#?}"
    );

    // The change *on* the unterminated line, so the marker travels with it.
    stage_lines(repo.path(), &diff, 0, &at(&diff, 0, &["-three", "+THREE"])).unwrap();
    assert_eq!(blob(repo.path(), ":a.txt"), "one\ntwo\nTHREE");
    let (staged, unstaged) = sides(repo.path(), "a.txt");
    assert_eq!(staged, ["-three", "+THREE"]);
    assert_eq!(unstaged, ["-one", "+ONE"]);

    // And the change *above* it, where the marker has to survive its `-three`
    // becoming context and the unpicked `+THREE`'s copy has to go with it.
    let repo = edited("part-nonl-2", "one\ntwo\nthree", "ONE\ntwo\nTHREE");
    let diff = unstaged_diff(repo.path());
    stage_lines(repo.path(), &diff, 0, &at(&diff, 0, &["-one", "+ONE"])).unwrap();
    assert_eq!(blob(repo.path(), ":a.txt"), "ONE\ntwo\nthree");
}

/// git carries a `\r` as content, so the rewriter has to as well: rewriting a
/// `-` to a space with anything that splits on lines would silently strip it
/// off every line it touched and stage a whole-file line-ending change.
#[test]
fn crlf_line_endings_survive_a_partial_stage() {
    if no_git() {
        return;
    }
    let repo = edited(
        "part-crlf",
        "one\r\ntwo\r\nthree\r\n",
        "ONE\r\ntwo\r\nTHREE\r\n",
    );
    let diff = unstaged_diff(repo.path());
    // git wrote the `\r`; `lines()` — which is how the status buffer draws a
    // body and how `at` finds one — is what would drop it.
    assert!(diff.hunks[0].body.contains("-three\r\n"), "{diff:#?}");

    let lines = at(&diff, 0, &["-three", "+THREE"]);
    stage_lines(repo.path(), &diff, 0, &lines).unwrap();
    assert_eq!(blob(repo.path(), ":a.txt"), "one\r\ntwo\r\nTHREE\r\n");
}

/// A selection of nothing but context stages nothing, and has to say so: the
/// patch would apply, change nothing, and look exactly like success.
#[test]
fn a_selection_with_no_change_in_it_is_refused() {
    if no_git() {
        return;
    }
    let repo = edited("part-empty", "one\ntwo\nthree\n", "ONE\ntwo\nthree\n");
    let diff = unstaged_diff(repo.path());

    assert!(stage_lines(repo.path(), &diff, 0, &[]).is_err());
    assert!(stage_lines(repo.path(), &diff, 0, &at(&diff, 0, &[" two"])).is_err());
    // Out-of-range indices name no line and so select nothing.
    assert!(stage_lines(repo.path(), &diff, 0, &[99]).is_err());
    assert!(stage_lines(repo.path(), &diff, 7, &[1]).is_err());
    // ...and the wrong side of the index is refused before any of that.
    assert!(unstage_lines(repo.path(), &diff, 0, &[1]).is_err());
    assert!(sides(repo.path(), "a.txt").0.is_empty(), "nothing staged");
}

/// The `@@` counts have to be recomputed, and a range that empties or fills has
/// to move its start by one — `-0,0` means "before the first line". Checked on
/// the patch itself, because a wrong count is what makes git reject a patch that
/// was otherwise right, and a right count on a wrong start is what makes it
/// accept one that is not.
#[test]
fn the_hunk_header_counts_what_the_body_now_holds() {
    if no_git() {
        return;
    }
    let repo = edited("part-header", "one\ntwo\nthree\nfour\nfive\n", "one\nfive\n");
    let diff = unstaged_diff(repo.path());
    let patch = diff
        .partial(0, &at(&diff, 0, &["-three"]), false)
        .unwrap();
    // Five lines in, four out: the two unpicked deletions are context now.
    assert!(patch.contains("@@ -1,5 +1,4 @@"), "{patch}");

    // Reversed, the same selection keeps the *new* side whole instead.
    let patch = diff.partial(0, &at(&diff, 0, &["-three"]), true).unwrap();
    assert!(patch.contains("@@ -1,3 +1,2 @@"), "{patch}");
}

// ------------------------------------------------- the text in the editor
//
// `gutter.rs` compares text nobody has saved with the index, so none of these
// write the edited text to disk: a test that did would pass with the working
// tree read instead.

/// What the index says about `rel`, and the changes `text` makes to it.
fn unsaved(repo: &Path, rel: &str, text: &str) -> (zemacs_git::Tracked, String, Vec<zemacs_git::Change>) {
    let at = zemacs_git::locate(&repo.join(rel)).expect("a file in a repository");
    let base = zemacs_git::indexed(&at).expect("a file in the index");
    let changes = zemacs_git::changes(&base, text).unwrap();
    (at, base, changes)
}

fn in_index(repo: &Path, rel: &str) -> String {
    git(repo, &["show", &format!(":0:{rel}")])
}

#[test]
fn unsaved_text_is_compared_with_the_index_in_runs_of_lines() {
    if no_git() {
        return;
    }
    let repo = init("gutter-changes");
    write(repo.path(), "a.txt", "one\ntwo\nthree\nfour\nfive\nsix\n");
    commit_all(repo.path(), "init");

    let (_, _, changes) = unsaved(repo.path(), "a.txt", "zero\none\nTWO\nthree\nfive\nsix\n");
    let seen: Vec<_> = changes
        .iter()
        .map(|c| (c.line, c.count, c.old_line, c.old.as_str()))
        .collect();
    assert_eq!(
        seen,
        [
            (0, 1, 0, ""),
            (2, 1, 1, "two\n"),
            // Deleted: nothing of the new text, and the line it stood before.
            (4, 0, 3, "four\n"),
        ]
    );
    // Unchanged text asks git nothing, and everything gone is one deletion.
    assert!(unsaved(repo.path(), "a.txt", "one\ntwo\nthree\nfour\nfive\nsix\n").2.is_empty());
    let (_, _, gone) = unsaved(repo.path(), "a.txt", "");
    assert_eq!((gone.len(), gone[0].line, gone[0].count), (1, 0, 0));
}

/// The property everything rests on, on every awkward file at once: staging
/// each change from the bottom up turns the index into the edited text, one
/// change at a time, and the file on disk never moves.
#[test]
fn staging_the_changes_one_by_one_makes_the_index_the_text() {
    if no_git() {
        return;
    }
    let long: String = (1..=40).map(|i| format!("line {i}\n")).collect();
    let cases = [
        ("no newline at the end", "a\nb\nc", "a\nB\nc\nd"),
        ("a newline gained", "a\nb", "a\nb\n"),
        ("a newline lost", "a\nb\n", "a\nb"),
        ("crlf", "a\r\nb\r\nc\r\n", "a\r\nB\r\nc\r\nd\r\n"),
        ("one line apart", "a\nb\nc\nd\ne\n", "A\nb\nC\nd\nE\n"),
        ("from empty", "", "x\ny\n"),
        ("to empty", "x\ny\n", ""),
        ("ends", &long, &format!("top\n{}bottom\n", long.replace("line 20\n", ""))),
        ("lines that look like a patch", "@@ -1 +1 @@\n-- a\n++ b\n", "@@ -1 +1 @@\n--- a\n++ b\n\\ c\n"),
        ("form feeds", "a\u{c}b\nc\n", "a\u{c}b\nC\u{2028}\n"),
    ];
    for (what, before, after) in cases {
        for rel in ["plain.txt", "sub dir/a \"q\" caf\u{e9}\\.txt", "1:x"] {
            let repo = init("gutter-stage");
            write(repo.path(), rel, before);
            write(repo.path(), "other.txt", "untouched\n");
            commit_all(repo.path(), "init");
            loop {
                let (at, base, changes) = unsaved(repo.path(), rel, after);
                let Some(last) = changes.last() else { break };
                zemacs_git::stage_change(&at, &base, after, last)
                    .unwrap_or_else(|e| panic!("{what}, {rel}: {e:#}"));
                let left = unsaved(repo.path(), rel, after).2.len();
                assert_eq!(left, changes.len() - 1, "{what}, {rel}: exactly one was staged");
            }
            assert_eq!(in_index(repo.path(), rel), after, "{what}, {rel}");
            assert_eq!(fs::read_to_string(repo.path().join(rel)).unwrap(), before, "{what}, {rel}");
        }
    }
}

/// `eol=crlf` keeps LF in the index and CRLF in the file. The marks must not
/// cover the whole file, and what is staged must be LF.
#[test]
fn a_file_whose_line_endings_git_converts_is_compared_and_staged_in_its_own() {
    if no_git() {
        return;
    }
    let repo = init("gutter-eol");
    write(repo.path(), ".gitattributes", "*.bat text eol=crlf\n");
    write(repo.path(), "a.bat", "one\r\ntwo\r\n");
    commit_all(repo.path(), "init");
    assert_eq!(in_index(repo.path(), "a.bat"), "one\ntwo\n");

    let text = "one\r\nTWO\r\n";
    let (at, base, changes) = unsaved(repo.path(), "a.bat", text);
    assert_eq!(changes.len(), 1);
    assert_eq!((changes[0].line, changes[0].old.as_str()), (1, "two\r\n"));
    zemacs_git::stage_change(&at, &base, text, &changes[0]).unwrap();
    assert_eq!(in_index(repo.path(), "a.bat"), "one\nTWO\n");
}

#[test]
fn a_change_is_refused_when_the_index_has_moved_on() {
    if no_git() {
        return;
    }
    let repo = init("gutter-stale");
    write(repo.path(), "a.txt", "one\ntwo\nthree\n");
    commit_all(repo.path(), "init");
    let (at, base, changes) = unsaved(repo.path(), "a.txt", "one\nTWO\nthree\n");
    write(repo.path(), "a.txt", "something\nelse\nentirely\n");
    git(repo.path(), &["add", "a.txt"]);
    assert!(zemacs_git::stage_change(&at, &base, "one\nTWO\nthree\n", &changes[0]).is_err());
    assert_eq!(in_index(repo.path(), "a.txt"), "something\nelse\nentirely\n");
}

#[test]
fn a_file_git_has_nothing_to_say_about_is_quiet() {
    if no_git() {
        return;
    }
    // Not in a repository at all.
    let bare = Temp::new("gutter-none");
    write(bare.path(), "a.txt", "x\n");
    assert_eq!(zemacs_git::locate(&bare.path().join("a.txt")), None);

    // No commits: an added file is in the index and has marks; nobody to blame.
    let repo = init("gutter-quiet");
    write(repo.path(), "added.txt", "x\n");
    git(repo.path(), &["add", "added.txt"]);
    let (at, _, changes) = unsaved(repo.path(), "added.txt", "x\ny\n");
    assert_eq!(changes.len(), 1);
    assert_eq!(zemacs_git::blame_line(&at, "x\ny\n", 0, 0), None);

    write(repo.path(), ".gitignore", "ignored.txt\n");
    write(repo.path(), "ignored.txt", "x\n");
    write(repo.path(), "untracked.txt", "x\n");
    fs::write(repo.path().join("binary"), b"\xff\x00\x01").unwrap();
    git(repo.path(), &["add", "binary"]);
    for rel in ["ignored.txt", "untracked.txt", "binary", "not-written-yet.txt"] {
        let at = zemacs_git::locate(&repo.path().join(rel)).unwrap();
        // The index is named all the same, so its next change can be noticed.
        assert!(at.index.ends_with("index"), "{rel}: {}", at.index.display());
        assert_eq!(zemacs_git::indexed(&at), None, "{rel}");
    }
    let inside = repo.path().join(".git/config");
    assert_eq!(zemacs_git::locate(&inside), None, "git's own files are nobody's");
}

#[cfg(unix)]
#[test]
fn a_symlink_is_the_file_it_points_at() {
    if no_git() {
        return;
    }
    let repo = init("gutter-link");
    write(repo.path(), "dot/rc", "x\n");
    commit_all(repo.path(), "init");
    let home = Temp::new("gutter-home");
    let link = home.path().join(".rc");
    std::os::unix::fs::symlink(repo.path().join("dot/rc"), &link).unwrap();
    let at = zemacs_git::locate(&link).unwrap();
    assert_eq!(at.path, Path::new("dot/rc"));
    assert_eq!(zemacs_git::indexed(&at).as_deref(), Some("x\n"));
}

#[test]
fn blame_names_a_committed_line_and_says_so_of_one_that_is_not() {
    if no_git() {
        return;
    }
    let repo = init("gutter-blame");
    write(repo.path(), "a b.txt", "one\ntwo\n");
    commit_all(repo.path(), "add the numbers");
    let at = zemacs_git::locate(&repo.path().join("a b.txt")).unwrap();
    let when: i64 = git(repo.path(), &["log", "-1", "--format=%at"]).trim().parse().unwrap();
    let text = "zero\none\ntwo\n";
    let say = |line| zemacs_git::blame_line(&at, text, line, when + 3 * 86_400);
    assert_eq!(say(0).as_deref(), Some("Not committed yet"));
    assert_eq!(say(1).as_deref(), Some("zemacs test, 3 days ago \u{b7} add the numbers"));
    assert_eq!(say(9), None, "past the end");
}

// -------------------------------------------------------------------- pages

#[test]
fn part_of_a_file_being_created_or_deleted_can_be_picked_at() {
    if no_git() {
        return;
    }
    let repo = init("partial-new");
    write(repo.path(), "old name.txt", "a\nb\nc\n");
    commit_all(repo.path(), "first");
    write(repo.path(), "new name.txt", "one\ntwo\nthree\n");
    git(repo.path(), &["add", "-A"]);
    let new = Path::new("new name.txt");
    let d = file_diff(repo.path(), new, Side::Staged).unwrap();
    unstage_lines(repo.path(), &d, 0, &at(&d, 0, &["+two"])).unwrap();
    assert_eq!(blob(repo.path(), ":new name.txt"), "one\nthree\n");
    assert_eq!(read(repo.path(), "new name.txt"), "one\ntwo\nthree\n");

    fs::remove_file(repo.path().join("old name.txt")).unwrap();
    let d = file_diff(repo.path(), Path::new("old name.txt"), Side::Unstaged).unwrap();
    stage_lines(repo.path(), &d, 0, &at(&d, 0, &["-b"])).unwrap();
    assert_eq!(blob(repo.path(), ":old name.txt"), "a\nc\n");
}

#[test]
fn the_status_lists_every_kind_of_change_under_its_heading() {
    if no_git() {
        return;
    }
    let repo = init("status");
    for name in ["keep.txt", "gone.txt", "old.txt"] {
        write(repo.path(), name, &format!("{name}\n2\n3\n4\n5\n"));
    }
    commit_all(repo.path(), "first commit");
    git(repo.path(), &["tag", "v1"]);
    write(repo.path(), "keep.txt", "keep.txt\n2\nTHREE\n4\n5\n");
    fs::remove_file(repo.path().join("gone.txt")).unwrap();
    git(repo.path(), &["mv", "old.txt", "new.txt"]);
    write(repo.path(), "caf\u{e9} \"q\".txt", "x\n");
    write(repo.path(), "dir/inner.txt", "x\n");

    let (tree, text, context) = page(repo.path(), Page::Status { args: vec![] });
    let short = git(repo.path(), &["rev-parse", "--short", "HEAD"]);
    assert_eq!(
        text,
        [
            "Head:   main first commit",
            "Tag:    v1",
            "",
            "Untracked files (2)",
            "caf\u{e9} \"q\".txt",
            "dir/",
            "",
            "Unstaged changes (2)",
            "deleted    gone.txt  \u{2212}5",
            "modified   keep.txt  +1 \u{2212}1",
            "",
            "Staged changes (1)",
            "renamed    old.txt \u{2192} new.txt",
            "",
            "Recent commits",
            &format!("{} main v1 first commit", short.trim()),
        ]
    );
    assert!(context.is_empty());
    // Opened, a file is its hunks; a directory is the files in it.
    let mut open = Open::new();
    let find = |t: &Tree, value: &str| t.nodes.iter().position(|n| n.value == value).unwrap();
    open.insert(tree.ident(find(&tree, "keep.txt")), true);
    assert!(drawn(&tree, &open).windows(3).any(|w| w == [" 2", "-3", "+THREE"]));
    let sub = pages::insides(repo.path(), "file", "dir/").unwrap();
    assert_eq!(drawn(&sub, &open), ["dir/inner.txt"]);
}

#[test]
fn an_empty_repository_says_so_and_a_clean_one_is_short() {
    if no_git() {
        return;
    }
    let repo = init("unborn");
    assert_eq!(page(repo.path(), Page::Status { args: vec![] }).1, ["Head:   main no commits yet"]);
    write(repo.path(), "a.txt", "a\n");
    commit_all(repo.path(), "first");
    git(repo.path(), &["checkout", "-q", "--detach"]);
    let (_, text, _) = page(repo.path(), Page::Status { args: vec![] });
    assert!(text[0].starts_with("Head:   ") && text[0].ends_with("detached first"), "{text:?}");
}

#[test]
fn what_is_ahead_and_behind_is_listed_for_the_upstream_and_the_push_remote() {
    if no_git() {
        return;
    }
    let (origin, mine) = (Temp::new("up"), Temp::new("mine"));
    let repo = forked("ahead");
    for bare in [&origin, &mine] {
        git(bare.path(), &["init", "-q", "--bare", "."]);
    }
    let url = |t: &Temp| t.path().to_str().unwrap().to_string();
    git(repo.path(), &["remote", "add", "origin", &url(&origin)]);
    git(repo.path(), &["remote", "add", "mine", &url(&mine)]);
    git(repo.path(), &["push", "-q", "origin", "main~1:refs/heads/main"]);
    git(repo.path(), &["branch", "-q", "--set-upstream-to=origin/main"]);
    git(repo.path(), &["push", "-q", "mine", "topic:refs/heads/main"]);
    git(repo.path(), &["config", "branch.main.pushRemote", "mine"]);
    let (_, text, _) = page(repo.path(), Page::Status { args: vec![] });
    let has = |line: &str| assert!(text.iter().any(|l| l == line), "{line:?} in {text:#?}");
    has("Merge:  origin/main first");
    has("Push:   mine/main on topic");
    has("Unpushed to origin/main (1)");
    has("Unpulled from mine/main (1)");
    has("Unpushed to mine/main (1)");
}

#[test]
fn a_merge_that_stops_says_what_is_left_to_do() {
    if no_git() {
        return;
    }
    let repo = forked("merge");
    assert!(!git_try(repo.path(), &["merge", "topic"]));
    let (tree, text, context) = page(repo.path(), Page::Status { args: vec![] });
    assert_eq!(context, ["merge"]);
    let at = text.iter().position(|l| l == "Merging branch 'topic'").expect("said");
    assert!(text[at + 1].starts_with("1 conflict to resolve and stage, then m m"), "{text:#?}");
    assert!(text.iter().any(|l| l.starts_with("unmerged   a.txt")), "{text:#?}");
    assert!(tree.diffs.iter().any(|d| d.what == "unmerged"));
}

#[test]
fn a_rebase_that_stops_lists_the_steps_to_come() {
    if no_git() {
        return;
    }
    let repo = forked("rebase");
    git(repo.path(), &["checkout", "-q", "topic"]);
    write(repo.path(), "b.txt", "b\n");
    commit_all(repo.path(), "after it");
    assert!(!git_try(repo.path(), &["rebase", "main"]));
    let (_, text, context) = page(repo.path(), Page::Status { args: vec![] });
    assert_eq!(context, ["rebase"]);
    assert!(text.iter().any(|l| l.starts_with("Rebasing topic onto ") && l.ends_with("(1/2)")), "{text:#?}");
    assert!(text.iter().any(|l| l.starts_with("pick ") && l.ends_with(" after it")), "{text:#?}");
    assert!(text.iter().any(|l| l.starts_with("stopped at ") && l.ends_with(" on topic")), "{text:#?}");
}

#[test]
fn a_log_is_one_section_per_commit_and_the_graph_goes_with_them() {
    if no_git() {
        return;
    }
    let repo = forked("log");
    git(repo.path(), &["merge", "-q", "-s", "ours", "topic", "-m", "together"]);
    let of = |args: &[&str], revs: &[&str]| Page::Log {
        args: args.iter().map(|s| s.to_string()).collect(),
        revs: revs.iter().map(|s| s.to_string()).collect(),
        files: vec![],
    };
    let (tree, text, _) = page(repo.path(), of(&["--graph", "-n256"], &["HEAD"]));
    assert_eq!(tree.nodes.len(), 4, "{text:#?}");
    assert!(text.len() > 4 && text.iter().any(|l| l.contains('╲')), "{text:#?}");
    assert!(tree.nodes.iter().all(|n| n.kind == "commit" && n.value.len() == 40));
    let (_, text, _) = page(repo.path(), of(&["--grep=topic", "--stat"], &["topic"]));
    assert_eq!(text.len(), 1, "{text:#?}");
    assert!(pages::load(repo.path(), &of(&[], &["--output=x"])).is_err(), "a revision is never a flag");
}

#[test]
fn a_commit_is_its_message_and_its_diff() {
    if no_git() {
        return;
    }
    let repo = init("show");
    write(repo.path(), "a.txt", "a\n");
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-q", "-m", "subject\n\nbody one\nbody two"]);
    git(repo.path(), &["tag", "-a", "v1", "-m", "notes on the tag"]);
    let what = Page::Commit { rev: "v1".into(), args: vec![], files: vec![] };
    let loaded = pages::load(repo.path(), &what).unwrap();
    assert_eq!(loaded.of, git(repo.path(), &["rev-parse", "HEAD"]).trim());
    let text = drawn(&loaded.tree, &Open::new());
    for line in ["subject", "body one", "1 file changed  +1 \u{2212}0", "new file   a.txt  +1", "+a"] {
        assert!(text.iter().any(|l| l == line), "{line:?} in {text:#?}");
    }
}

#[test]
fn branches_and_tags_are_listed_with_where_they_stand() {
    if no_git() {
        return;
    }
    let repo = forked("refs-page");
    git(repo.path(), &["branch", "-q", "--set-upstream-to=main", "topic"]);
    git(repo.path(), &["tag", "v1"]);
    let (tree, text, _) = page(repo.path(), Page::Refs);
    assert!(text.iter().any(|l| l.contains("\u{25cf} main")), "{text:#?}");
    assert!(text.iter().any(|l| l.contains("topic") && l.contains("main ahead 1, behind 1")), "{text:#?}");
    assert!(tree.nodes.iter().any(|n| n.kind == "tag" && n.value == "v1"));
    let sub = pages::insides(repo.path(), "branch", "topic").unwrap();
    assert!(drawn(&sub, &Open::new())[0].ends_with("on topic"));
}

#[test]
fn blame_groups_the_lines_of_one_commit_and_knows_the_one_before() {
    if no_git() {
        return;
    }
    let repo = init("blame");
    write(repo.path(), "a.txt", "one\ntwo\nthree\n");
    commit_all(repo.path(), "first");
    write(repo.path(), "a.txt", "one\nTWO\nthree\n");
    commit_all(repo.path(), "second");
    let (tree, text, _) = page(repo.path(), Page::Blame { rev: String::new(), file: "a.txt".into() });
    assert_eq!(tree.nodes.len(), 3, "{text:#?}");
    assert!(text[2].ends_with(" second") && text[3] == "TWO", "{text:#?}");
    let first = git(repo.path(), &["rev-parse", "HEAD~1"]);
    assert_eq!(tree.nodes[1].data, ["2".to_string(), format!("{} a.txt", first.trim())]);
}

#[test]
fn a_stash_with_untracked_files_shows_them() {
    if no_git() {
        return;
    }
    let repo = two_hunks("stash-page");
    write(repo.path(), "extra.txt", "x\n");
    git(repo.path(), &["stash", "push", "-q", "-u", "-m", "for later"]);
    let (_, text, _) = page(repo.path(), Page::Stashes);
    assert_eq!(text, ["stash@{0} On main: for later"]);
    let (_, text, _) = page(repo.path(), Page::Stash { name: "stash@{0}".into(), args: vec![] });
    assert!(text.iter().any(|l| l.contains("extra.txt")), "{text:#?}");
}

// ------------------------------------------------------------------ running

#[test]
fn git_asks_this_editor_for_a_message_and_waits_for_the_answer() {
    if no_git() {
        return;
    }
    let repo = init("desk");
    write(repo.path(), "a.txt", "a\n");
    git(repo.path(), &["add", "-A"]);
    let commit = |text: &'static str, ready: bool| {
        let desk = Arc::new(Desk::new().unwrap());
        let answers = desk.clone();
        zemacs_git::exec::step(repo.path(), &Step::git(["commit", "-s"]), Some(&desk), &AtomicU32::new(0), move |file| {
            assert!(file.ends_with(".git/COMMIT_EDITMSG"), "{file:?}");
            let template = fs::read_to_string(&file).unwrap();
            assert!(template.contains("Signed-off-by:"), "git's own template, switches and all: {template}");
            fs::write(&file, format!("{text}\n{template}")).unwrap();
            answers.answer(ready).unwrap();
        })
    };
    let given_up = commit("no", false);
    assert!(!given_up.ok() && given_up.out.contains("problem with the editor"), "{given_up:?}");
    let ran = commit("written here", true);
    assert!(ran.ok(), "{ran:?}");
    assert!(ran.say().ends_with("] written here"), "{:?}", ran.say());
    assert_eq!(git(repo.path(), &["log", "--format=%s"]).trim(), "written here");
}

#[test]
fn a_command_that_fails_says_why_in_one_line() {
    if no_git() {
        return;
    }
    let repo = forked("fails");
    let ran = run(repo.path(), Step::git(["merge", "topic"]));
    assert!(!ran.ok() && ran.say().contains("CONFLICT"), "{ran:?}");
    let ran = run(repo.path(), Step::git(["checkout", "no such thing"]));
    assert_eq!(ran.shown, "git checkout 'no such thing'");
    assert!(ran.say().starts_with("error: pathspec"), "{ran:?}");
}

/// What a command started may keep its output open long after it: a hook that
/// goes on, or the ssh that `ControlPersist` leaves behind. git is done when git
/// is, and what it had said by then is kept.
#[test]
fn a_command_is_over_when_git_is_whatever_it_left_running() {
    if no_git() {
        return;
    }
    let repo = two_hunks("lingering");
    let hook = repo.path().join(".git/hooks/post-commit");
    fs::write(&hook, "#!/bin/sh\necho from the hook\nsleep 3 &\n").unwrap();
    std::process::Command::new("chmod").arg("+x").arg(&hook).status().unwrap();
    let begun = std::time::Instant::now();
    let ran = run(repo.path(), Step::git(["commit", "-qam", "over"]));
    assert!(ran.ok() && ran.out.contains("from the hook"), "{ran:?}");
    assert!(begun.elapsed().as_secs_f32() < 2.0, "{:?}", begun.elapsed());
}

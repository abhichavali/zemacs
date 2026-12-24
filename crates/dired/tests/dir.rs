//! Integration tests. Every one of these builds a real directory tree in a
//! temporary directory and drives the public API against it — nothing is
//! mocked, because the exact behaviour of the filesystem *is* what this crate
//! is. Trees clean themselves up on [`Drop`], including on a panicking test.
//!
//! One thing is asserted over and over, because it is the way this crate can
//! hurt someone: [`zemacs_dired::delete`] stays inside what it was pointed at,
//! whatever symlinks are lying around. What a listing looks like, and that a key
//! pressed on a row means the file drawn there, is `crates/app/src/dired.rs`'s.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use zemacs_dired::Listing;

// ------------------------------------------------------------- scaffolding

/// A temp directory that deletes itself. Not worth a dependency.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "zemacs-dired-{}-{}-{tag}",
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

    fn join(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    fn file(&self, rel: &str, body: &str) -> PathBuf {
        let path = self.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, body).unwrap();
        path
    }

    fn dir(&self, rel: &str) -> PathBuf {
        let path = self.join(rel);
        fs::create_dir_all(&path).unwrap();
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        // A test may have left a directory unreadable on purpose; make it
        // removable again rather than leaking it into /tmp forever.
        #[cfg(unix)]
        restore_permissions(&self.0);
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
fn restore_permissions(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
    let Ok(read) = fs::read_dir(dir) else { return };
    for item in read.flatten() {
        if item.file_type().is_ok_and(|k| k.is_dir()) {
            restore_permissions(&item.path());
        }
    }
}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

fn list(dir: &Path) -> Listing {
    zemacs_dired::list(dir, false).unwrap()
}

fn names(listing: &Listing) -> Vec<String> {
    listing
        .entries
        .iter()
        .map(|e| e.name.to_string_lossy().into_owned())
        .collect()
}

fn entry<'a>(listing: &'a Listing, name: &str) -> &'a zemacs_dired::Entry {
    listing
        .entries
        .iter()
        .find(|e| e.name == OsStr::new(name))
        .unwrap_or_else(|| panic!("no entry named {name} in {:?}", names(listing)))
}

// ------------------------------------------------------------------ tests

#[test]
fn hidden_files_appear_only_when_asked_and_dotdot_always_does() {
    let temp = Temp::new("hidden");
    temp.file(".config", "x\n");
    temp.file("visible.txt", "x\n");
    temp.dir(".git");
    temp.dir("src");

    let plain = zemacs_dired::list(temp.path(), false).unwrap();
    assert_eq!(names(&plain), ["..", "src", "visible.txt"]);

    let all = zemacs_dired::list(temp.path(), true).unwrap();
    assert_eq!(
        names(&all),
        [".", "..", ".git", "src", ".config", "visible.txt"]
    );
    assert!(entry(&all, ".config").is_hidden());
    assert!(!entry(&all, "..").is_hidden() && entry(&all, "..").is_dot());
    assert!(!entry(&all, "visible.txt").is_hidden());

    // `..` is a directory that leads out of here, whichever way it is listed.
    for listing in [&plain, &all] {
        let up = entry(listing, "..");
        assert!(up.is_dir, "`..` should be a directory");
        assert_eq!(
            fs::canonicalize(&up.path).unwrap(),
            fs::canonicalize(temp.path().parent().unwrap()).unwrap()
        );
    }
}

#[test]
fn directories_come_first_and_names_sort_the_way_a_person_would() {
    let temp = Temp::new("grouping");
    temp.dir("zzz-dir");
    temp.dir("Aaa-dir");
    for name in ["page 10.txt", "Page 2.txt", "page 1.txt", "aaa.txt", "v007", "v8"] {
        temp.file(name, "x");
    }
    let listing = zemacs_dired::list(temp.path(), true).unwrap();
    assert_eq!(
        names(&listing),
        [".", "..", "Aaa-dir", "zzz-dir", "aaa.txt", "page 1.txt", "Page 2.txt", "page 10.txt", "v007", "v8"]
    );
}

#[test]
fn rename_moves_a_file_and_refuses_to_clobber() {
    let temp = Temp::new("rename");
    let from = temp.file("old.txt", "body\n");
    let to = temp.join("new.txt");
    temp.file("occupied.txt", "someone else\n");

    zemacs_dired::rename(&from, &to).unwrap();
    assert!(!from.exists() && to.exists());
    assert_eq!(fs::read_to_string(&to).unwrap(), "body\n");

    // Onto an existing file: refused, and the victim is untouched.
    let err = zemacs_dired::rename(&to, &temp.join("occupied.txt"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("already exists"), "{err}");
    assert_eq!(
        fs::read_to_string(temp.join("occupied.txt")).unwrap(),
        "someone else\n"
    );
    assert!(to.exists());

    // A missing source is an error, not a silent success.
    let err = zemacs_dired::rename(&temp.join("ghost"), &temp.join("x"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("does not exist"), "{err}");

    // Directories move too, contents and all.
    temp.file("tree/inner/deep.txt", "deep\n");
    zemacs_dired::rename(&temp.join("tree"), &temp.join("moved")).unwrap();
    assert_eq!(
        fs::read_to_string(temp.join("moved/inner/deep.txt")).unwrap(),
        "deep\n"
    );

    // A dangling symlink counts as an occupied destination: `exists()` would
    // say the path is free and the rename would silently eat the link.
    #[cfg(unix)]
    {
        symlink(Path::new("nowhere"), &temp.join("dangling"));
        let err = zemacs_dired::rename(&to, &temp.join("dangling"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("already exists"), "{err}");
        assert!(fs::symlink_metadata(temp.join("dangling")).is_ok());
    }
}

#[test]
fn copy_duplicates_a_file_and_a_whole_tree() {
    let temp = Temp::new("copy");
    let file = temp.file("a.txt", "contents\n");
    zemacs_dired::copy(&file, &temp.join("b.txt")).unwrap();
    assert_eq!(
        fs::read_to_string(temp.join("b.txt")).unwrap(),
        "contents\n"
    );
    assert!(file.exists(), "copy is not a move");

    // Refuses to overwrite, and leaves the destination as it was.
    let err = zemacs_dired::copy(&file, &temp.join("b.txt"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("already exists"), "{err}");
    assert_eq!(
        fs::read_to_string(temp.join("b.txt")).unwrap(),
        "contents\n"
    );

    // A tree, recursively.
    temp.file("tree/top.txt", "top\n");
    temp.file("tree/inner/deep.txt", "deep\n");
    temp.dir("tree/inner/empty");
    #[cfg(unix)]
    symlink(Path::new("../top.txt"), &temp.join("tree/inner/link"));

    let dest = temp.join("clone");
    zemacs_dired::copy(&temp.join("tree"), &dest).unwrap();
    assert_eq!(fs::read_to_string(dest.join("top.txt")).unwrap(), "top\n");
    assert_eq!(
        fs::read_to_string(dest.join("inner/deep.txt")).unwrap(),
        "deep\n"
    );
    assert!(dest.join("inner/empty").is_dir());
    // The original is still whole.
    assert!(temp.join("tree/inner/deep.txt").exists());

    // A symlink is copied as a symlink, not followed and flattened.
    #[cfg(unix)]
    {
        let link = dest.join("inner/link");
        assert!(fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("../top.txt"));
    }

    // Copying a missing source is an error rather than an empty file.
    assert!(zemacs_dired::copy(&temp.join("ghost"), &temp.join("g")).is_err());
    assert!(!temp.join("g").exists());
}

#[test]
fn copy_refuses_to_recurse_into_itself() {
    let temp = Temp::new("copy-into-self");
    temp.file("tree/a.txt", "a\n");
    let tree = temp.join("tree");

    for destination in ["tree/copy", "tree/a/b/c"] {
        let err = zemacs_dired::copy(&tree, &temp.join(destination))
            .unwrap_err()
            .to_string();
        assert!(err.contains("into itself"), "{destination}: {err}");
        assert!(!temp.join(destination).exists());
    }

    // Onto itself, which is the degenerate case of the same bug.
    assert!(zemacs_dired::copy(&tree, &tree).is_err());

    // A sibling whose name merely starts the same way is not inside it.
    zemacs_dired::copy(&tree, &temp.join("treeish")).unwrap();
    assert!(temp.join("treeish/a.txt").exists());

    // And through a symlink: `link` *is* `tree`, so this is still self-copy.
    #[cfg(unix)]
    {
        symlink(&tree, &temp.join("link-to-tree"));
        let err = zemacs_dired::copy(&tree, &temp.join("link-to-tree/inside"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("into itself"), "{err}");
        assert!(!tree.join("inside").exists());
    }
    // The source survived every refusal intact.
    assert_eq!(names(&list(&tree)), ["..", "a.txt"]);
}

#[test]
fn delete_removes_a_file_and_a_whole_tree() {
    let temp = Temp::new("delete");
    let file = temp.file("doomed.txt", "x\n");
    zemacs_dired::delete(&file).unwrap();
    assert!(!file.exists());

    // Deleting it twice is an error, not a panic.
    let err = zemacs_dired::delete(&file).unwrap_err().to_string();
    assert!(err.contains("doomed.txt"), "{err}");

    temp.file("tree/a.txt", "a\n");
    temp.file("tree/inner/b.txt", "b\n");
    temp.dir("tree/inner/empty");
    temp.file("keep.txt", "keep\n");

    zemacs_dired::delete(&temp.join("tree")).unwrap();
    assert!(!temp.join("tree").exists());
    // Nothing outside the tree moved.
    assert_eq!(fs::read_to_string(temp.join("keep.txt")).unwrap(), "keep\n");

    // An empty directory is the trivial case of the same walk.
    let empty = temp.dir("empty");
    zemacs_dired::delete(&empty).unwrap();
    assert!(!empty.exists());
}

/// The most dangerous function in the crate, pinned down.
#[cfg(unix)]
#[test]
fn deleting_a_symlink_never_touches_what_it_points_at() {
    let temp = Temp::new("delete-symlink");
    let precious = temp.dir("precious");
    temp.file("precious/photo.jpg", "irreplaceable\n");
    temp.file("precious/nested/more.txt", "also irreplaceable\n");
    let elsewhere = temp.file("elsewhere.txt", "not mine\n");

    // 1. A symlink *to a directory*, deleted directly.
    let link = temp.join("link-to-precious");
    symlink(&precious, &link);
    assert!(
        zemacs_dired::list(&link, false).is_ok(),
        "setup"
    );
    zemacs_dired::delete(&link).unwrap();
    assert!(
        fs::symlink_metadata(&link).is_err(),
        "the link should be gone"
    );
    assert_eq!(
        fs::read_to_string(precious.join("photo.jpg")).unwrap(),
        "irreplaceable\n"
    );
    assert!(precious.join("nested/more.txt").exists());

    // 2. Links *inside* a tree being deleted recursively: the same rule has to
    //    hold at every level of the walk, not only at the top.
    let victim = temp.dir("victim");
    temp.file("victim/own.txt", "mine\n");
    symlink(&precious, &victim.join("dir-link"));
    symlink(&elsewhere, &victim.join("file-link"));
    symlink(&precious, &temp.dir("victim/deep").join("dir-link"));
    symlink(Path::new("/nonexistent-target"), &victim.join("broken"));
    // A link pointing at the victim's own parent, which is the shape that
    // would delete the entire temp directory if the walk followed links.
    symlink(temp.path(), &victim.join("up-link"));

    zemacs_dired::delete(&victim).unwrap();
    assert!(!victim.exists());
    assert_eq!(
        fs::read_to_string(precious.join("photo.jpg")).unwrap(),
        "irreplaceable\n"
    );
    assert!(precious.join("nested/more.txt").exists());
    assert_eq!(fs::read_to_string(&elsewhere).unwrap(), "not mine\n");
    // The parent survived: the up-link was unlinked, not walked.
    assert!(temp.path().is_dir());

    // 3. A symlink to a *file* is likewise unlinked, target untouched.
    let file_link = temp.join("link-to-file");
    symlink(&elsewhere, &file_link);
    zemacs_dired::delete(&file_link).unwrap();
    assert!(fs::symlink_metadata(&file_link).is_err());
    assert_eq!(fs::read_to_string(&elsewhere).unwrap(), "not mine\n");
}

#[test]
fn create_dir_and_create_file_make_things_and_refuse_bad_names() {
    let temp = Temp::new("create");

    let dir = zemacs_dired::create_dir(temp.path(), "new dir").unwrap();
    assert_eq!(dir, temp.join("new dir"));
    assert!(dir.is_dir());

    let file = zemacs_dired::create_file(temp.path(), "notes.txt").unwrap();
    assert_eq!(file, temp.join("notes.txt"));
    assert_eq!(fs::read_to_string(&file).unwrap(), "");

    // Neither clobbers, and creating over a file never truncates it.
    fs::write(&file, "precious\n").unwrap();
    assert!(zemacs_dired::create_file(temp.path(), "notes.txt").is_err());
    assert!(zemacs_dired::create_dir(temp.path(), "new dir").is_err());
    assert!(zemacs_dired::create_dir(temp.path(), "notes.txt").is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "precious\n");

    // A name is one component: nothing a prompt can be answered with escapes.
    for bad in ["", ".", "..", "../escape", "sub/deep.txt", "/etc/passwd"] {
        assert!(
            zemacs_dired::create_file(temp.path(), bad).is_err(),
            "created a file named {bad:?}"
        );
        assert!(
            zemacs_dired::create_dir(temp.path(), bad).is_err(),
            "created a directory named {bad:?}"
        );
    }
    assert!(!temp.path().parent().unwrap().join("escape").exists());

    // Awkward but legal names are legal.
    for good in ["-rf", "a b c", "quo\"te", "café.rs", "$(touch pwned)"] {
        let path = zemacs_dired::create_file(temp.path(), good).unwrap();
        assert!(path.exists(), "{good}");
    }
    assert!(!temp.join("pwned").exists(), "no shell was involved");

    let listing = zemacs_dired::list(temp.path(), false).unwrap();
    assert!(names(&listing).contains(&"$(touch pwned)".into()), "{:?}", names(&listing));
}

/// Non-UTF-8 names are real on unix, which is why [`zemacs_dired::Entry::name`]
/// is an `OsString`. Some filesystems (APFS, HFS+) reject them outright at
/// creation with `EILSEQ`; there the test reports and stops rather than
/// pretending to have proven anything.
#[cfg(unix)]
#[test]
fn a_non_utf8_name_lists_and_renames() {
    use std::os::unix::ffi::OsStrExt;

    let temp = Temp::new("non-utf8");
    let name = OsStr::from_bytes(b"bad\xFFname").to_os_string();
    let path = temp.join("x").with_file_name(&name);

    if fs::write(&path, "bytes\n").is_err() {
        eprintln!(
            "skipping non-UTF-8 name test: {} rejects the name (APFS and HFS+ \
             enforce valid UTF-8; the code path is exercised on ext4/xfs/btrfs)",
            temp.path().display()
        );
        return;
    }
    temp.file("normal.txt", "x\n");

    let listing = list(temp.path());
    let found = listing
        .entries
        .iter()
        .find(|e| e.name == name)
        .expect("the non-UTF-8 name did not survive listing");
    // The bytes are intact, not replaced by U+FFFD.
    assert_eq!(found.name.as_bytes(), b"bad\xFFname");
    assert_eq!(found.path, path);

    // And the real path still works, which is the point of keeping it.
    let renamed = temp
        .join("x")
        .with_file_name(OsStr::from_bytes(b"good\xFEname"));
    zemacs_dired::rename(&found.path, &renamed).unwrap();
    assert!(fs::symlink_metadata(&renamed).is_ok());
    assert!(fs::symlink_metadata(&path).is_err());
    let listing = list(temp.path());
    assert!(listing.entries.iter().any(|e| Some(&*e.name) == renamed.file_name()));
    zemacs_dired::delete(&renamed).unwrap();
}

#[cfg(unix)]
#[test]
fn a_broken_symlink_still_lists() {
    let temp = Temp::new("broken-link");
    symlink(Path::new("/nowhere/at/all"), &temp.join("broken"));
    symlink(Path::new("loop"), &temp.join("loop"));
    temp.file("real.txt", "x\n");

    let listing = list(temp.path());
    let broken = entry(&listing, "broken");
    assert!(broken.is_symlink);
    // Not a directory, because opening it lands nowhere.
    assert!(!broken.is_dir);
    assert_eq!(
        broken.link_target.as_deref(),
        Some(Path::new("/nowhere/at/all"))
    );
    // Degraded, not absent: the link's own lstat still answered.
    assert!(broken.modified.is_some());

    // A link pointing at itself resolves to nothing and must not hang.
    let looping = entry(&listing, "loop");
    assert!(looping.is_symlink && !looping.is_dir);

    // And it can still be deleted, which is usually why you are looking at it.
    zemacs_dired::delete(&broken.path).unwrap();
    assert!(fs::symlink_metadata(temp.join("broken")).is_err());
}

#[test]
fn unreadable_and_missing_directories_are_errors_not_panics() {
    let temp = Temp::new("errors");

    let err = zemacs_dired::list(&temp.join("ghost"), false)
        .unwrap_err()
        .to_string();
    assert!(err.contains("listing"), "{err}");

    // A file is not a directory.
    let file = temp.file("a.txt", "x\n");
    assert!(zemacs_dired::list(&file, false).is_err());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = temp.dir("locked");
        fs::write(locked.join("secret.txt"), "x\n").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        // Root ignores the mode bits, so there is nothing to assert there.
        if fs::read_dir(&locked).is_ok() {
            eprintln!("skipping unreadable-directory assertion: running as root");
        } else {
            let err = zemacs_dired::list(&locked, false)
                .unwrap_err()
                .to_string();
            assert!(err.contains("locked"), "{err}");
        }
        // The parent still lists it, with whatever metadata it could get.
        let listing = list(temp.path());
        let entry = entry(&listing, "locked");
        assert!(entry.is_dir);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// A whole session: list, act, re-list — the loop the UI runs.
#[test]
fn a_dired_session_survives_a_round_trip() {
    let temp = Temp::new("session");
    temp.file("keep.txt", "keep\n");
    temp.file("doomed.txt", "bye\n");
    temp.dir("src");

    let doomed = entry(&list(temp.path()), "doomed.txt").path.clone();
    zemacs_dired::delete(&doomed).unwrap();
    // ...and the copy and rename a user would do next.
    zemacs_dired::copy(&temp.join("keep.txt"), &temp.join("src/keep.txt")).unwrap();
    zemacs_dired::rename(&temp.join("keep.txt"), &temp.join("kept.txt")).unwrap();
    let new_dir = zemacs_dired::create_dir(temp.path(), "build").unwrap();
    zemacs_dired::create_file(&new_dir, "log.txt").unwrap();

    let after = zemacs_dired::list(temp.path(), false).unwrap();
    assert_eq!(names(&after), ["..", "build", "src", "kept.txt"]);
    assert_eq!(names(&list(&new_dir)), ["..", "log.txt"]);
    assert_eq!(
        fs::read_to_string(temp.join("src/keep.txt")).unwrap(),
        "keep\n"
    );
}

/// `OsString` names round-trip through the public API without going via `str`.
#[test]
fn entries_keep_their_real_paths() {
    let temp = Temp::new("paths");
    let path = temp.file("café.rs", "x\n");
    let listing = list(temp.path());
    let entry = entry(&listing, "café.rs");
    assert_eq!(entry.path, path);
    assert_eq!(entry.name, OsString::from("café.rs"));
    assert!(!entry.is_dir && !entry.is_symlink && entry.link_target.is_none());
    assert_eq!(entry.len, 2);
    assert!(!entry.readonly);
    #[cfg(unix)]
    assert_ne!(entry.mode & 0o400, 0, "readable by its owner");
}

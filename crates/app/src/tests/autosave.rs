//! Auto-save: copy names, and that the writes and drops leave the main
//! thread in order.

use super::*;

/// The whole reason for mangling instead of using the basename: two
/// `mod.rs` open at once must not auto-save over each other.
#[test]
fn auto_save_names_are_per_path() {
    let Some(a) = autosave_file(Path::new("/a/src/mod.rs")) else {
        return; // no HOME, nothing to name it under
    };
    let b = autosave_file(Path::new("/b/src/mod.rs")).expect("HOME is set");
    assert_ne!(a, b);
    assert!(a.ends_with("#!a!src!mod.rs#"));
}

/// The sweep runs on the main thread, inside the editor lock, every thirty
/// seconds. What it may not do there is *write*: a couple of megabytes is
/// milliseconds on an SSD and unbounded on a network mount, and a hitch on a
/// clock rather than on a keystroke is the one nobody can reproduce.
///
/// Asserted by holding the auto-save thread rather than by timing a disk,
/// which is the only version of this that is not a coin toss on a fast
/// machine: with the writer parked on a channel, a sweep that wrote for
/// itself would have left the copy on disk before it returned. It did not,
/// and the copy still lands once the thread is let go — which is the other
/// half, and the half that matters.
#[test]
fn the_sweep_queues_the_write_instead_of_doing_it() {
    let name = std::env::temp_dir()
        .join(fixture("autosave"))
        .join("held.txt");
    let copy = autosave_file(&name).expect("a home directory");
    let _ = std::fs::remove_file(&copy);

    // Park the writer on a channel nobody has sent to yet. Every job behind
    // this one — including the sweep's — is stuck until `go` is dropped.
    let (go, hold) = crossbeam_channel::unbounded::<()>();
    autosave_queue(move || {
        let _ = hold.recv();
    });

    let mut ed = Editor::new();
    ed.load("one\n", Some(name.clone()), None);
    ed.apply(EditorCommand::InsertText("edited ".into()));

    let started = Instant::now();
    autosave_all(&ed);
    let queued = started.elapsed();
    let landed_early = copy.exists();

    // Released before the first assertion: a panic here with the writer
    // still parked would hang every other test that auto-saves.
    drop(go);
    autosave_flush();

    assert!(
        !landed_early,
        "the sweep wrote {copy:?} itself while the auto-save thread was held"
    );
    assert!(
        queued < Duration::from_millis(100),
        "the sweep took {queued:?} with the writer parked — it waited for it"
    );
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "edited one\n");
    let _ = std::fs::remove_file(&copy);
}

/// A save drops the recovery copy, and the drop has to go through the same
/// queue as the writes. Straight to `remove_file` it could overtake a sweep
/// still holding the buffer's text and put the copy *back* — newer than the
/// file that was just written, which is precisely how zemacs decides there
/// is something to recover. You would be offered your own saved text back.
#[test]
fn forgetting_a_copy_cannot_overtake_the_write_it_supersedes() {
    let name = std::env::temp_dir()
        .join(fixture("autosave_forget"))
        .join("saved.txt");
    let copy = autosave_file(&name).expect("a home directory");
    let _ = std::fs::remove_file(&copy);

    let (go, hold) = crossbeam_channel::unbounded::<()>();
    autosave_queue(move || {
        let _ = hold.recv();
    });

    let mut ed = Editor::new();
    ed.load("one\n", Some(name.clone()), None);
    ed.apply(EditorCommand::InsertText("edited ".into()));
    autosave_all(&ed); // queued behind the parked job
    ed.buffer.modified = false; // ...and now the real save lands
    autosave_forget(&ed.buffer);

    drop(go);
    autosave_flush();

    assert!(
        !copy.exists(),
        "{copy:?} outlived the save that superseded it"
    );
}

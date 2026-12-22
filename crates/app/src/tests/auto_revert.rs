//! Auto-revert: which buffers follow their file, which are left alone, and
//! how often the sweep runs.

use super::*;

/// The revert sweep slows down for nobody looking — unfocused, or focused
/// and untouched for [`IDLE_AFTER`] — and only then.
#[test]
fn the_revert_sweep_backs_off_when_idle() {
    let fast = REVERT_EVERY;
    let slow = REVERT_EVERY * 4;
    assert_eq!(revert_period(true, Duration::ZERO), fast);
    assert_eq!(revert_period(true, IDLE_AFTER - Duration::from_millis(1)), fast);
    assert_eq!(revert_period(true, IDLE_AFTER), slow);
    assert_eq!(revert_period(false, Duration::ZERO), slow);
}

// --- auto-revert ------------------------------------------------------

/// The one thing auto-revert must never do.
#[test]
fn a_modified_buffer_is_not_reverted_out_from_under_you() {
    let path = scratch("unsaved.txt", "one\ntwo\nthree\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &path, &resolve_init_path(), &mut Remote::default());
    let mut watch = Revert::default();
    watch.poll(&mut ed); // first sight: records the stamp, reverts nothing

    // typed, not saved
    ed.apply(EditorCommand::InsertText("edited ".into()));
    let mine = ed.buffer.text.to_string();
    assert!(ed.buffer.modified);

    // ...and now the file moves underneath it
    std::fs::write(&path, "ONE\nTWO\nTHREE\n").unwrap();
    touch_forward(&path);
    watch.poll(&mut ed);

    assert_eq!(ed.buffer.text.to_string(), mine, "unsaved edits survive");
    assert!(ed.buffer.modified, "and the buffer is still dirty");
    // silence would be worse than the clobbering: you would find out at `:w`
    assert!(ed.status.contains("changed on disk"), "{}", ed.status);
    let _ = std::fs::remove_file(&path);
}

/// An edit made before the sweep's first look at a file is not a change on
/// disk: the file is still the version the buffer was read from.
#[test]
fn an_edit_before_the_first_sweep_is_not_called_a_change_on_disk() {
    let path = scratch("quick.txt", "one\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &path, &resolve_init_path(), &mut Remote::default());
    ed.apply(EditorCommand::InsertText("edited ".into()));
    ed.status.clear();

    Revert::default().poll(&mut ed);

    assert!(!ed.status.contains("changed on disk"), "{}", ed.status);
    assert_eq!(ed.buffer.text.to_string(), "edited one\n", "and the edit stands");
    let _ = std::fs::remove_file(&path);
}

/// The other half: an untouched buffer follows the file, and point stays on
/// the line it was on rather than at the offset it was at.
#[test]
fn an_unmodified_buffer_follows_the_file_and_keeps_point() {
    let path = scratch("external.txt", "alpha\nbeta\ngamma\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &path, &resolve_init_path(), &mut Remote::default());
    let mut watch = Revert::default();
    watch.poll(&mut ed);
    ed.buffer.move_to_line_col(2, 1); // on `gamma`

    // Two lines inserted above: an offset would drift, a line number does not.
    std::fs::write(&path, "one\ntwo\nalpha\nbeta\ngamma\n").unwrap();
    touch_forward(&path);
    watch.poll(&mut ed);

    assert_eq!(ed.buffer.text.to_string(), "one\ntwo\nalpha\nbeta\ngamma\n");
    assert_eq!(ed.buffer.cursor_line_col(), (2, 1));
    assert!(!ed.buffer.modified, "reverted text is what is on disk");
    let _ = std::fs::remove_file(&path);
}

/// Writing a file must not revert the buffer that wrote it — the mtime moved
/// but the text did not, and a revert would throw point at the top.
#[test]
fn saving_does_not_revert_the_buffer_that_saved() {
    let path = scratch("saved.txt", "alpha\nbeta\ngamma\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &path, &resolve_init_path(), &mut Remote::default());
    let mut watch = Revert::default();
    watch.poll(&mut ed);

    ed.buffer.move_to_line_col(2, 0);
    ed.apply(EditorCommand::InsertText("delta ".into()));
    let at = ed.buffer.cursor;
    save_file(&mut ed, None, Save::Guarded, &mut Remote::default());
    touch_forward(&path); // a save moves the stamp; make sure it is noticed
    watch.poll(&mut ed);

    assert_eq!(ed.buffer.text.to_string(), "alpha\nbeta\ndelta gamma\n");
    assert_eq!(ed.buffer.cursor, at, "point did not move");
    assert!(!ed.status.contains("reverted"), "{}", ed.status);
    let _ = std::fs::remove_file(&path);
}

/// The reason this got faster and wider: an agent rewrites files you are
/// not looking at, and a buffer you have to visit before it catches up is a
/// buffer that lied to you until you visited it.
#[test]
fn a_parked_buffer_follows_its_file_without_being_visited() {
    let one = scratch("parked_one.txt", "alpha\nbeta\n");
    let two = scratch("parked_two.txt", "gamma\ndelta\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &one, &resolve_init_path(), &mut Remote::default());
    open_file(&mut ed, &two, &resolve_init_path(), &mut Remote::default()); // `one` is now parked
    assert_eq!(ed.buffer.path.as_deref(), Some(two.as_path()));

    let mut watch = Revert::default();
    watch.poll(&mut ed); // first sight of both

    // The agent writes the file nobody is looking at.
    std::fs::write(&one, "ALPHA\nBETA\nGAMMA\n").unwrap();
    touch_forward(&one);
    watch.poll(&mut ed);

    let parked = ed
        .others
        .iter()
        .find(|b| b.path.as_deref() == Some(one.as_path()))
        .expect("still open");
    assert_eq!(parked.text.to_string(), "ALPHA\nBETA\nGAMMA\n");
    assert!(!parked.modified);
    // ...and the live buffer was not touched in the process.
    assert_eq!(ed.buffer.text.to_string(), "gamma\ndelta\n");
    assert!(ed.status.contains("reverted"), "{}", ed.status);
    let _ = std::fs::remove_file(&one);
    let _ = std::fs::remove_file(&two);
}

/// ...and it comes back *coloured*, without being visited.
///
/// The whole chain, because every link in it was part of the bug: core has
/// to name the buffer, the request has to be made for a buffer that is not
/// live, the queue has to keep it instead of folding it into the live one,
/// and the result has to land on its own buffer rather than being tested
/// against a revision that has nothing to do with it. Before this, a file
/// an agent rewrote came back correct and completely colourless and stayed
/// that way until you switched to it and typed.
#[test]
fn a_parked_buffer_is_recoloured_after_it_reverts() {
    let parked = scratch("recolour_parked.rs", "fn parked() {}\n");
    let live = scratch("recolour_live.rs", "fn live() {}\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &parked, &resolve_init_path(), &mut Remote::default());
    let id = ed.buffer.id;
    open_file(&mut ed, &live, &resolve_init_path(), &mut Remote::default()); // `parked` is now parked

    let highlighter = zemacs_syntax::spawn_worker();
    let mut watch = Revert::default();
    watch.poll(&mut ed); // first sight of both

    let after = "fn parked() { let s = \"two\"; }\n";
    std::fs::write(&parked, after).unwrap();
    touch_forward(&parked);
    watch.poll(&mut ed);
    assert!(
        ed.buffer_by_id(id).unwrap().highlights.is_empty(),
        "the spans it had describe text that is gone"
    );

    request_pending_parses(&mut ed, &highlighter);
    // The parse is on another thread, so this is a frame loop with the
    // frames taken out: the same two calls the app makes, until one lands.
    for _ in 0..200 {
        adopt_highlights(&mut ed, &highlighter);
        if !ed.buffer_by_id(id).unwrap().highlights.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    // Not merely "some spans": the colours of the text it now holds.
    assert_eq!(
        ed.buffer_by_id(id).unwrap().highlights,
        zemacs_syntax::highlight("rust", after),
    );
    // ...and the live buffer, which nobody asked about, was left alone.
    assert!(ed.buffer.highlights.is_empty());
    let _ = std::fs::remove_file(&live);
    let _ = std::fs::remove_file(&parked);
}

/// The safety property, in the direction that used to be unreachable: an
/// unsaved *parked* buffer is not clobbered either.
#[test]
fn a_modified_parked_buffer_is_left_alone_too() {
    let one = scratch("parked_dirty.txt", "alpha\n");
    let two = scratch("parked_other.txt", "beta\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &one, &resolve_init_path(), &mut Remote::default());
    ed.apply(EditorCommand::InsertText("typed ".into()));
    let mine = ed.buffer.text.to_string();
    open_file(&mut ed, &two, &resolve_init_path(), &mut Remote::default());

    let mut watch = Revert::default();
    watch.poll(&mut ed);
    std::fs::write(&one, "ONE\n").unwrap();
    touch_forward(&one);
    watch.poll(&mut ed);

    let parked = ed
        .others
        .iter()
        .find(|b| b.path.as_deref() == Some(one.as_path()))
        .expect("still open");
    assert_eq!(parked.text.to_string(), mine, "unsaved edits survive");
    assert!(parked.modified);
    assert!(ed.status.contains("changed on disk"), "{}", ed.status);
    let _ = std::fs::remove_file(&one);
    let _ = std::fs::remove_file(&two);
}

/// A long session must not accumulate one map entry per file ever opened.
#[test]
fn closed_files_are_forgotten() {
    let path = scratch("forgotten.txt", "x\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &path, &resolve_init_path(), &mut Remote::default());
    let mut watch = Revert::default();
    watch.poll(&mut ed);
    assert!(watch.seen.contains_key(&path));

    ed.kill_buffer(0);
    watch.poll(&mut ed);
    assert!(!watch.seen.contains_key(&path));
    let _ = std::fs::remove_file(&path);
}

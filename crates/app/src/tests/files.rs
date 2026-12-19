//! Saving: what is written when, the atomic write, symlinks, backups, the
//! scratchpad fork, and the question before clobbering a changed file.

use super::*;

#[test]
fn init_sentinel_resolves_to_the_config() {
    let mut ed = Editor::new();
    let init = resolve_init_path();
    open_file(&mut ed, Path::new("@init"), &init, &mut Remote::default());
    // Either it loaded the config or it reported why; it must never be the
    // literal path "@init".
    assert_ne!(ed.buffer.path.as_deref(), Some(Path::new("@init")));
}

// --- saving --------------------------------------------------------

/// Emacs' `save-buffer`, and the reason it is worth having: a save that
/// always writes moves the mtime of every file you so much as look at,
/// which `make`, a file watcher and `git status` all read as a change — and
/// it spends the backup slot on a copy identical to what is already there.
#[test]
fn saving_a_buffer_with_no_changes_writes_nothing() {
    let path = scratch("untouched.txt", "one\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &path, &resolve_init_path(), &mut Remote::default());
    assert!(!ed.buffer.modified);

    // Something else wrote the file after we opened it. If the save went
    // through it would clobber this with the buffer's copy; the point is
    // that it does not go through at all.
    std::fs::write(&path, "theirs\n").unwrap();
    touch_forward(&path);
    save_file(&mut ed, None, Save::Guarded, &mut Remote::default());

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "theirs\n");
    assert!(ed.status.contains("no changes"), "{}", ed.status);
    // ...and it is not the changed-on-disk question either. There is
    // nothing to ask about, because there is nothing to write.
    assert!(ed.prompt.is_none(), "asked about a save it was not making");

    // One keystroke later there is something to save, and it saves.
    ed.apply(EditorCommand::InsertText("mine ".into()));
    save_file(&mut ed, None, Save::Forced, &mut Remote::default());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine one\n");
    let _ = std::fs::remove_file(&path);
}

/// The exception, and the reason the check is not simply `!modified`: a
/// save-as is asking for a file that does not exist yet, so whether the
/// buffer has been touched says nothing about whether the target needs
/// writing.
#[test]
fn a_save_as_writes_even_when_nothing_was_typed() {
    let from = scratch("original.txt", "content\n");
    let to = from.with_file_name("copy.txt");
    let _ = std::fs::remove_file(&to);
    let mut ed = Editor::new();
    open_file(&mut ed, &from, &resolve_init_path(), &mut Remote::default());
    assert!(!ed.buffer.modified);

    save_file(&mut ed, Some(to.clone()), Save::Guarded, &mut Remote::default());
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "content\n");
    let _ = std::fs::remove_file(&from);
    let _ = std::fs::remove_file(&to);
}

/// `*scratch*` is a named buffer you come back to, so naming it after a
/// file must not consume it. It forks: the file gets an ordinary buffer and
/// the scratchpad stays a scratchpad.
#[test]
fn saving_the_scratchpad_forks_it_instead_of_consuming_it() {
    let path = scratch("from_scratch.rs", "");
    let _ = std::fs::remove_file(&path);
    let mut ed = Editor::new();
    // Buffer 1 is `*scratch*` in a fresh editor — go and stand on it.
    ed.switch_buffer_id(1);
    assert_eq!(ed.buffer.kind, BufferKind::Scratch);
    ed.apply(EditorCommand::InsertText("fn main() {}\n".into()));
    let scratch_id = ed.buffer.id;

    save_file(&mut ed, Some(path.clone()), Save::Guarded, &mut Remote::default());

    // The file is on disk...
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "fn main() {}\n");
    // ...the live buffer is an ordinary one visiting it, with none of a
    // scratchpad's properties left on it...
    assert_eq!(ed.buffer.kind, BufferKind::Text);
    assert_eq!(ed.buffer.path.as_ref(), Some(&path));
    assert_eq!(ed.buffer.name(), "from_scratch.rs");
    assert!(!ed.buffer.modified);
    assert_ne!(ed.buffer.id, scratch_id, "the scratchpad was consumed");
    // ...the language followed the extension, which is the thing the old
    // in-place rename had to bump the revision by hand to get...
    assert_eq!(ed.buffer.language.as_deref(), Some("rust"));
    // ...and `*scratch*` is still there, still itself, still holding what
    // was typed into it.
    let kept = ed
        .buffers()
        .find(|b| b.id == scratch_id)
        .expect("the scratchpad survived");
    assert_eq!(kept.kind, BufferKind::Scratch);
    assert_eq!(kept.name(), "*scratch*");
    assert_eq!(kept.text.to_string(), "fn main() {}\n");
    assert!(kept.path.is_none(), "the scratchpad kept no file behind it");
    let _ = std::fs::remove_file(&path);
}

/// The fork needs somewhere to land. A buffer already visiting the target
/// would swallow it — `Editor::load` switches to an open path rather than
/// adopting text — so this is refused before anything is written rather
/// than leaving that buffer stale against a file that moved under it.
#[test]
fn forking_the_scratchpad_onto_an_open_file_is_refused() {
    let path = scratch("occupied.txt", "theirs\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &path, &resolve_init_path(), &mut Remote::default());
    ed.switch_buffer_id(1);
    assert_eq!(ed.buffer.kind, BufferKind::Scratch);
    ed.apply(EditorCommand::InsertText("mine\n".into()));

    save_file(&mut ed, Some(path.clone()), Save::Guarded, &mut Remote::default());

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "theirs\n");
    assert!(ed.status.contains("already open"), "{}", ed.status);
    assert_eq!(ed.buffer.kind, BufferKind::Scratch, "still on the scratchpad");
    let _ = std::fs::remove_file(&path);
}

/// The mode bits have to survive the rename, or every save of a shell
/// script silently takes its executable bit off.
#[test]
#[cfg(unix)]
fn an_atomic_write_keeps_the_files_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let path = scratch("script.sh", "#!/bin/sh\necho one\n");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();

    write_file(&path, "#!/bin/sh\necho two\n").unwrap();

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "#!/bin/sh\necho two\n");
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755, "the executable bit survived the save");
    let _ = std::fs::remove_file(&path);
}

/// A dotfile is routinely a symlink into a repository. `rename` swaps a
/// name, so without following the link first a save would put a real file
/// where the link was and leave the repository untouched.
#[test]
#[cfg(unix)]
fn saving_through_a_symlink_writes_the_file_it_points_at() {
    let real = scratch("real-target.txt", "before\n");
    let dir = real.parent().unwrap().to_path_buf();
    let link = dir.join("link-to-target.txt");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(&real, &link).unwrap();

    write_file(&link, "after\n").unwrap();

    assert_eq!(std::fs::read_to_string(&real).unwrap(), "after\n");
    assert!(
        std::fs::symlink_metadata(&link).unwrap().is_symlink(),
        "the link is still a link"
    );
    let _ = std::fs::remove_file(&link);
    let _ = std::fs::remove_file(&real);
}

/// The promise, stated as a test: a write that fails leaves the file it was
/// replacing exactly as it was. `fs::write` fails this — it has already
/// truncated by the time anything can go wrong.
#[test]
#[cfg(unix)]
fn a_failed_write_leaves_the_original_alone() {
    use std::os::unix::fs::PermissionsExt;
    // Its own directory, because making it read-only is the way to force
    // the failure and that must not stop the other tests writing.
    let dir = std::env::temp_dir().join(fixture("failed_write"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("precious.txt");
    std::fs::write(&path, "the original\n").unwrap();

    // No new files in here, so the temp file cannot be created.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let outcome = write_file(&path, "the replacement\n");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert!(outcome.is_err(), "the write really did fail");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "the original\n",
        "a failed save is a save that did not happen"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The previous saved version is what a backup is for, and the count is
/// bounded so a long-lived file does not keep every save it ever had.
#[test]
fn backups_are_numbered_and_pruned_to_the_last_twenty() {
    let path = scratch("versioned.txt", "v0\n");
    let store = std::env::temp_dir().join(fixture("backup"));
    let _ = std::fs::remove_dir_all(&store);

    // One more save than the cap, so the pruning arm actually runs.
    for version in 0..=BACKUP_KEEP {
        std::fs::write(&path, format!("v{version}\n")).unwrap();
        backup_into(&store, &path);
    }

    let stem = format!("#{}#", path.to_string_lossy().replace('/', "!"));
    let mut kept: Vec<String> = std::fs::read_dir(&store)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(&stem))
        .collect();
    kept.sort();

    assert_eq!(kept.len(), BACKUP_KEEP, "kept exactly the cap");
    // The *oldest* is the one that goes: v0 was pruned, and the newest
    // backup holds the contents from just before the last save.
    assert!(!kept.contains(&format!("{stem}.~1~")), "v0's backup was pruned");
    assert_eq!(
        std::fs::read_to_string(store.join(format!("{stem}.~{}~", BACKUP_KEEP + 1))).unwrap(),
        format!("v{BACKUP_KEEP}\n"),
        "the newest backup is the version the last save replaced"
    );
    let _ = std::fs::remove_dir_all(&store);
    let _ = std::fs::remove_file(&path);
}

/// The clobber this closes: edit here, let something else write the file,
/// then save. The old behaviour overwrote it without a word.
#[test]
fn saving_over_a_file_that_changed_underneath_asks_first() {
    let path = scratch("contested.txt", "mine\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &path, &resolve_init_path(), &mut Remote::default());
    ed.apply(EditorCommand::InsertText("edited ".into()));

    // Somebody else — `git pull`, a formatter, an agent.
    std::fs::write(&path, "theirs\n").unwrap();
    touch_forward(&path);
    save_file(&mut ed, None, Save::Guarded, &mut Remote::default());

    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "theirs\n",
        "the file was not written while the question was open"
    );
    let prompt = ed.prompt.as_ref().expect("a confirmation is open");
    assert_eq!(prompt.kind, PromptKind::Confirm);
    assert!(prompt.label.contains("changed on disk"), "{}", prompt.label);

    // "no" is anything that is not `yes`, and it must leave the file alone.
    ed.prompt.as_mut().unwrap().text = "n".into();
    for cmd in ed.handle_key(Key::Enter) {
        ed.apply(cmd);
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "theirs\n");
    assert!(ed.pending_confirm.is_none(), "the parked save was dropped");
    let _ = std::fs::remove_file(&path);
}

/// And `yes` goes through — the prompt is a speed bump, not a wall.
#[test]
fn confirming_the_clobber_writes_the_buffer() {
    let path = scratch("conceded.txt", "mine\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &path, &resolve_init_path(), &mut Remote::default());
    ed.apply(EditorCommand::InsertText("edited ".into()));
    std::fs::write(&path, "theirs\n").unwrap();
    touch_forward(&path);

    save_file(&mut ed, None, Save::Guarded, &mut Remote::default());
    ed.prompt.as_mut().unwrap().text = "yes".into();
    // The answer comes back as `Confirmed(SaveFile(..))`, which is the
    // whole mechanism: dispatching it must reach the *forced* save rather
    // than land back on the guard and ask again.
    let answer = ed.handle_key(Key::Enter);
    assert_eq!(
        answer,
        vec![EditorCommand::Confirmed(Box::new(EditorCommand::SaveFile(
            Some(path.clone())
        )))]
    );
    save_file(&mut ed, Some(path.clone()), Save::Forced, &mut Remote::default());

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "edited mine\n");
    assert!(!ed.buffer.modified);
    let _ = std::fs::remove_file(&path);
}

/// The stamp has to be re-taken on every path that puts the buffer back in
/// sync, or the *next* save asks about a change that was already settled.
#[test]
fn a_save_after_a_revert_does_not_ask() {
    let path = scratch("settled.txt", "one\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &path, &resolve_init_path(), &mut Remote::default());
    let mut watch = Revert::default();
    watch.poll(&mut ed);

    std::fs::write(&path, "two\n").unwrap();
    touch_forward(&path);
    watch.poll(&mut ed); // unmodified, so this reverts and re-syncs

    ed.apply(EditorCommand::InsertText("three ".into()));
    save_file(&mut ed, None, Save::Guarded, &mut Remote::default());

    assert!(ed.prompt.is_none(), "nothing to ask about after a revert");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "three two\n");
    let _ = std::fs::remove_file(&path);
}

/// A notebook's buffer holds cells and its file holds JSON, so `:w` must
/// never write the buffer: it asks the buffer's codec for the file's text, and
/// only the codec's answer — `SaveText` — reaches the disk, through the same
/// write, backups and bookkeeping as any other save.
#[test]
fn a_codec_buffer_is_saved_with_the_text_its_codec_answers() {
    let path = scratch("cells.ipynb", "{\"cells\": []}\n");
    let mut ed = Editor::new();
    open_file(&mut ed, &path, &resolve_init_path(), &mut Remote::default());
    ed.apply(EditorCommand::SetCodec(Some("ZEMACS::NOTEBOOK-CODEC".into())));
    ed.apply(EditorCommand::InsertText("# %% [code] a\n".into()));

    save_file(&mut ed, None, Save::Guarded, &mut Remote::default());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"cells\": []}\n", "the rendering was written");
    let asked = std::mem::take(&mut ed.pending_lisp);
    assert_eq!(asked.len(), 1);
    assert!(asked[0].starts_with(&format!("(ZEMACS::NOTEBOOK-CODEC :save {} ", ed.buffer.id)), "{asked:?}");
    assert!(ed.buffer.modified, "nothing is saved until the codec answers");

    let id = ed.buffer.id;
    let at = ed.buffer.change_count();
    save_text(&mut ed, id, path.clone(), "{\"cells\": [1]}\n".into(), at, &mut Remote::default());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"cells\": [1]}\n");
    assert!(!ed.buffer.modified);
    assert!(ed.pending_lisp.is_empty(), "an answer is not asked about again");
    assert_eq!(ed.buffer.visited, disk_stamp(&path), "its own save must not look like someone else's");

    // An answer for a buffer that is no longer in front is refused, not
    // written under the wrong name.
    save_text(&mut ed, id + 99, path.clone(), "wrong".into(), at, &mut Remote::default());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"cells\": [1]}\n");

    // Typed while the codec was writing: saved text, but a modified buffer.
    ed.apply(EditorCommand::InsertText("x".into()));
    save_file(&mut ed, None, Save::Guarded, &mut Remote::default());
    assert_eq!(ed.codec_saves, 1, ":wq has a save to wait for");
    ed.apply(EditorCommand::InsertText("y".into()));
    save_text(&mut ed, id, path.clone(), "{}\n".into(), at, &mut Remote::default());
    assert_eq!(ed.codec_saves, 0);
    assert!(ed.buffer.modified, "an edit made during the save was marked saved");
    let _ = std::fs::remove_file(&path);
}

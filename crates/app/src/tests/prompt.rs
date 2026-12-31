//! The prompt's sources: the find-file listing from the filesystem and grep
//! results that arrive after the pattern moved on.

use super::*;

/// A search that finishes after the pattern moved on is not shown: only the
/// answer for what the prompt still says lands, whatever order they arrive.
#[test]
fn a_grep_for_a_pattern_typed_past_is_dropped() {
    let mut ed = Editor::new();
    let mut prompt = zemacs_core::Prompt::new(PromptKind::Grep, "Search project: ", Vec::new());
    prompt.text = "foo".into();
    ed.prompt = Some(prompt);
    let (tx, rx) = std::sync::mpsc::channel();
    let at = |r: &str| PathBuf::from(r);
    tx.send(("fo".to_string(), at("/a"), vec!["a.rs:1:fo".to_string()])).unwrap();
    tx.send(("foo".to_string(), at("/b"), vec!["b.rs:2:foo".to_string()])).unwrap();
    tx.send(("f".to_string(), at("/c"), vec!["c.rs:3:f".to_string()])).unwrap();
    let mut shown = None;
    adopt_grep(&mut ed, &rx, &mut shown);
    assert_eq!(ed.prompt.as_ref().unwrap().items, ["b.rs:2:foo"]);
    // ...and the root that `Enter` joins onto is the one *those* hits had.
    assert_eq!(shown, Some((at("/b"), "foo".to_string())));
}

/// The project root behind a preview is a climb to `/` with a `stat` per marker
/// per directory, and the preview is refreshed on every turn of the loop: it is
/// looked up for a candidate that needs one, once, and never with no picker up.
#[test]
fn a_turn_of_the_loop_with_no_picker_open_looks_for_no_project() {
    let dir = std::env::temp_dir().join(fixture("preview_root"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hit.rs"), "fn hit() {}\n").unwrap();
    let asked = std::cell::Cell::new(0);
    let turn = |ed: &mut Editor| {
        refresh_preview(ed, |_| {
            asked.set(asked.get() + 1);
            dir.clone()
        })
    };

    let mut ed = Editor::new();
    turn(&mut ed);
    assert_eq!(asked.get(), 0, "nothing is being previewed");

    let mut prompt = zemacs_core::Prompt::new(PromptKind::Grep, "Search project: ", vec!["hit.rs:1:fn hit() {}".into()]);
    prompt.refilter();
    ed.prompt = Some(prompt);
    turn(&mut ed);
    assert_eq!(ed.preview.as_ref().map(|p| p.lines[0].as_str()), Some("fn hit() {}"), "under the root");
    turn(&mut ed);
    assert_eq!(asked.get(), 1, "the same candidate again is not looked up again");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `find-file` completes and opens from the directory the editor is in, so that is
/// where it looks for what to show too: in a project's root the same name is another
/// file, or none.
#[test]
fn a_file_being_found_is_previewed_from_where_it_would_be_opened() {
    let mut ed = Editor::new();
    let mut prompt = zemacs_core::Prompt::new(PromptKind::File, "Find file: ", vec!["src/tests/prompt.rs".into()]);
    prompt.refilter();
    ed.prompt = Some(prompt);
    refresh_preview(&mut ed, |_| PathBuf::from("/nowhere"));
    let first = ed.preview.as_ref().and_then(|p| p.lines.first()).cloned();
    assert!(first.is_some_and(|l| l.starts_with("//!")), "this file, from the crate a test runs in");
}

#[test]
fn file_prompt_completes_from_the_filesystem() {
    let dir = std::env::temp_dir().join(fixture("completion"));
    let _ = std::fs::create_dir_all(dir.join("sub"));
    std::fs::write(dir.join("alpha.rs"), "").unwrap();
    std::fs::write(dir.join(".hidden"), "").unwrap();

    let mut ed = Editor::new();
    ed.open_prompt(PromptKind::File);
    ed.prompt.as_mut().unwrap().text = format!("{}/", dir.display());
    let mut last = None;
    refresh_file_completions(&mut ed, &mut last, &mut Remote::default());

    let items = &ed.prompt.as_ref().unwrap().items;
    assert!(items.iter().any(|i| i.ends_with("alpha.rs")));
    // directories are marked, dotfiles are not offered
    assert!(items.iter().any(|i| i.ends_with("sub/")));
    assert!(!items.iter().any(|i| i.contains(".hidden")));

    // typing a filename filters without re-reading the directory
    ed.prompt.as_mut().unwrap().text = format!("{}/alph", dir.display());
    ed.prompt.as_mut().unwrap().refilter();
    assert_eq!(
        ed.prompt.as_ref().unwrap().current().map(|s| s.ends_with("alpha.rs")),
        Some(true)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Reaching `~/.config` is half of "browse the whole filesystem", and not
/// opening every listing on `.git` is the other half.
#[test]
fn dotfiles_appear_only_once_you_type_a_dot() {
    let dir = std::env::temp_dir().join(fixture("hidden"));
    let _ = std::fs::create_dir_all(dir.join(".config"));
    std::fs::write(dir.join("plain.txt"), "").unwrap();

    let mut ed = Editor::new();
    ed.open_prompt(PromptKind::File);
    let mut last = None;

    ed.prompt.as_mut().unwrap().text = format!("{}/", dir.display());
    refresh_file_completions(&mut ed, &mut last, &mut Remote::default());
    let items = &ed.prompt.as_ref().unwrap().items;
    assert!(items.iter().any(|i| i.ends_with("plain.txt")));
    assert!(!items.iter().any(|i| i.ends_with(".config/")));

    // ...and the dot re-lists the same directory rather than being filtered
    // out of the answer it already had.
    ed.prompt.as_mut().unwrap().text = format!("{}/.", dir.display());
    refresh_file_completions(&mut ed, &mut last, &mut Remote::default());
    let items = &ed.prompt.as_ref().unwrap().items;
    assert!(items.iter().any(|i| i.ends_with(".config/")));
    assert!(items.iter().any(|i| i.ends_with("plain.txt")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn completions_are_dropped_when_the_prompt_closes() {
    let mut ed = Editor::new();
    let mut last = Some("/somewhere".to_string());
    refresh_file_completions(&mut ed, &mut last, &mut Remote::default());
    assert_eq!(last, None);
}

//! `%draw-page`: a whole page in one call, each row with a key.
//!
//! What is pinned is what a mode drawing a page leans on: that a row can be
//! found by its key whatever its text says, that the cursor stays on its row
//! when the page is drawn again in another order, that a cell's properties are
//! `overlay-put`'s and an icon is found by name (yours before the shipped one),
//! and that a file cannot be overwritten by mistake. `string-width` is here too,
//! since lining a page up is what it is for.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, HlKind, Shared};

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            let ed = shared.lock().unwrap();
            panic!("timed out waiting for {what}; status={:?} text={:?}", ed.status, ed.buffer.text.to_string());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_page_is_drawn_whole_and_its_rows_are_found_by_key() {
    let dir = std::env::temp_dir().join(format!("zemacs_draw_page-{}", std::process::id()));
    let runtime = dir.join("runtime");
    for (icons, name) in [(dir.join("icons"), "mine"), (runtime.join("icons"), "mine"), (runtime.join("icons"), "shipped")] {
        std::fs::create_dir_all(&icons).unwrap();
        std::fs::write(icons.join(format!("{name}.svg")), "<svg/>").unwrap();
    }
    std::env::set_var("ZEMACS_RUNTIME", &runtime);
    let init = dir.join("init.lisp");
    std::fs::write(&init, "(in-package :zemacs)\n(message \"ready\")\n").unwrap();
    let (_tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(_tx, shared.clone(), init);
    wait(&shared, "the init file", |ed| ed.messages.iter().any(|m| m == "ready").then_some(()));
    let ask = |tag: &str, form: &str| {
        lisp.eval(format!("(message (format nil \"{tag} ~s\" {form}))"));
        wait(&shared, tag, |ed| ed.messages.iter().rev().find_map(|m| m.strip_prefix(&format!("{tag} ")).map(String::from)))
    };

    shared.lock().unwrap().apply(EditorCommand::CreateBuffer("*page*".into()));
    let here = shared.lock().unwrap().buffer.id;
    let page = |rows: &str, cursor: &str| format!("(%draw-page {here} (list {rows}) {cursor})");

    // A cell is a string or a string with properties; a row that is not a list
    // is a blank line; a name with a newline in it is one line all the same.
    let rows = r#"(list 0 "Title") nil
        (list 7 "  " (list "seven" :point t :face "keyword") " " (list "big" :scale 1.5 :weight :bold))
        (list 9 (list "" :icon "mine" :face "string") (list "" :icon "shipped") (list "" :icon "nowhere") (format nil "a~%b"))"#;
    assert_eq!(ask("drawn", &page(rows, "t")), "T");
    {
        let ed = shared.lock().unwrap();
        assert_eq!(ed.buffer.text.to_string(), "Title\n\n  seven big\n      a\u{fffd}b");
        assert_eq!(ed.buffer.cursor_line_col(), (2, 2), "on the first row, where `:point' says");
        let faces: Vec<_> = ed.buffer.overlays().iter().filter_map(|o| Some((o.start, o.face?))).collect();
        assert_eq!(faces, [(9, HlKind::Keyword), (19, HlKind::String)]);
        let big = ed.buffer.overlays().iter().find(|o| o.scale.is_some()).unwrap();
        assert_eq!((big.scale, big.bold), (Some(150), Some(true)));
        let icons: Vec<_> = ed.buffer.overlays().iter().filter_map(|o| o.icon.as_deref()).collect();
        let at = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
        assert_eq!(icons, [at(dir.join("icons/mine.svg")), at(runtime.join("icons/shipped.svg"))]);
    }

    // Lisp asks which row it is on, and where one is.
    assert_eq!(ask("key", "(%query \"row-key\" 0 0)"), "7");
    assert_eq!(ask("place", "(%query \"row-position\" 9 0)"), "25", "past what is blank");

    // Drawn again upside down: the cursor goes with its row, not its line.
    let rows = r#"(list 9 "nine") (list 8 "eight") (list 7 (list "seven" :point t))"#;
    assert_eq!(ask("again", &page(rows, "nil")), "T");
    assert_eq!(shared.lock().unwrap().buffer.cursor_line_col(), (2, 0));
    // ...or to the row it is told.
    assert_eq!(ask("told", &page(rows, "8")), "T");
    assert_eq!(shared.lock().unwrap().buffer.cursor_line_col(), (1, 0));

    // A buffer with a file behind it is somebody's text.
    shared.lock().unwrap().load("notes.txt", Some(dir.join("notes.txt")), None);
    let file = shared.lock().unwrap().buffer.id;
    assert_eq!(ask("refused", &format!("(%draw-page {file} (list (list 1 \"gone\")) t)")), "NIL");
    assert_eq!(shared.lock().unwrap().buffer.text.to_string(), "notes.txt");

    assert_eq!(
        ask("width", "(list (string-width \"abc\") (string-width \"漢字.txt\") (string-width (format nil \"e~ax\" (code-char #x301))))"),
        "(3 8 2)"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

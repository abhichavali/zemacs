//! `..`, the row above the files: `runtime/modes/dired.lisp` over a listing.
//!
//! It is there whatever is done to the files, it is where the cursor starts only
//! when there are none, and it is not one of them: not in `dired-files`, not in
//! the counts, and not marked with the rest. What opening it does, and that no
//! verb of the application's takes it for a file, is in `crates/app/src/dired.rs`.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{BufferKind, Editor, EditorCommand, FileRow, Listing, PageCursor, Shared};

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            let ed = shared.lock().unwrap();
            let seen = &ed.messages[ed.messages.len().saturating_sub(8)..];
            panic!("timed out waiting for {what}; last={seen:#?} text=\n{}", ed.buffer.text);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn runtime(file: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime");
    std::fs::canonicalize(dir.join(file)).unwrap().display().to_string()
}

fn file(id: i64, name: &str, len: u64, ago: i64) -> FileRow {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    FileRow {
        id,
        name: name.into(),
        path: format!("/work/{name}"),
        len,
        modified: Some(now - ago),
        mode: 0o644,
        ..Default::default()
    }
}

fn directory(id: i64, name: &str) -> FileRow {
    FileRow { is_dir: true, mode: 0o755, ..file(id, name, 96, 30) }
}

/// `..`, `.` and three files, the way the application sends them.
fn files() -> Vec<FileRow> {
    vec![directory(-1, "."), directory(-2, ".."), file(3, "a.rs", 1_234, 30), directory(4, "docs"), file(5, "z.txt", 12, 90)]
}

/// The key of each row that has one, top to bottom.
fn keys(ed: &Editor) -> Vec<i64> {
    ed.buffer.row_keys().filter(|&key| key != 0).collect()
}

fn on(ed: &Editor) -> i64 {
    ed.buffer.row_key(ed.buffer.cursor_line_col().0)
}

#[test]
fn the_way_up_is_above_the_files_whatever_is_done_to_them_and_is_not_one() {
    let dir = std::env::temp_dir().join(format!("zemacs_dired_parent-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("ZEMACS_RUNTIME", runtime(""));
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n(load {:?} :verbose nil :print nil)\n\
             (handler-case (progn (load {:?} :verbose nil :print nil) (message \"ready\"))\n\
               (error (e) (message (format nil \"failed: ~a\" e))))\n",
            runtime("library.lisp"),
            runtime("modes/dired.lisp"),
        ),
    )
    .unwrap();
    let (tx, rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    let said = wait(&shared, "the module", |ed| {
        ed.messages.iter().find(|m| *m == "ready" || m.starts_with("failed")).cloned()
    });
    assert_eq!(said, "ready");
    let ask = |form: &str| {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let tag = format!("answer-{} ", N.fetch_add(1, Ordering::Relaxed));
        lisp.eval(format!("(message (format nil \"{tag}~s\" (handler-case {form} (error (e) (princ-to-string e)))))"));
        wait(&shared, form, |ed| ed.messages.iter().rev().find_map(|m| m.strip_prefix(&tag).map(String::from)))
    };
    let put = |change: &dyn Fn(&mut Listing)| {
        let mut ed = shared.lock().unwrap();
        change(&mut ed.listing);
        ed.listing.version += 1;
    };
    let draw = |form: &str| {
        put(&|_| {});
        assert_eq!(ask(&format!("(progn {form} (%dired-draw))")), "NIL", "{form}");
        shared.lock().unwrap().buffer.text.to_string()
    };
    let rows = || keys(&shared.lock().unwrap());
    let cursor = || on(&shared.lock().unwrap());
    let move_to = |key: i64| {
        let mut ed = shared.lock().unwrap();
        let at = ed.buffer.row_start(ed.buffer.row_of(key).expect("a row"));
        ed.apply(EditorCommand::MoveTo(at));
    };
    {
        let mut ed = shared.lock().unwrap();
        ed.show_named(BufferKind::Dired, Some("/work"), "");
        ed.buffer.major_mode = "dired-mode".into();
        ed.viewport_cols = 100;
        ed.listing = Listing {
            buffer: ed.buffer.id,
            version: 1,
            dir: "/work".into(),
            cursor: PageCursor::First,
            files: files(),
            ..Default::default()
        };
    }

    // As shipped: `..` and not `.`, first, with the cursor on the first file under
    // it; an icon and a name, and nothing else about the directory above.
    let page = draw("nil");
    assert_eq!(rows(), [-2, 4, 3, 5], "{page}");
    assert_eq!(cursor(), 4);
    assert!(page.lines().nth(1).unwrap().contains("1 folder · 2 files · 1.2 KB"), "it was counted:\n{page}");
    assert_eq!(page.lines().nth(3).unwrap().trim(), "..", "{page}");
    {
        let ed = shared.lock().unwrap();
        let up = |o: &&zemacs_core::Overlay| o.icon.as_deref().is_some_and(|i| i.ends_with("/icons/up.svg"));
        assert_eq!(ed.buffer.overlays().iter().filter(up).count(), 1);
        let col = |key| ed.buffer.row_start(ed.buffer.row_of(key).unwrap()) - ed.buffer.line_start(ed.buffer.row_of(key).unwrap());
        assert_eq!(col(-2), col(4), "not in line with the names");
    }

    // In any order, and above the headings, of which it is under none.
    for order in [
        "(setf *dired-reverse* t)",
        "(setf *dired-directories-first* nil)",
        "(setf *dired-sort* :size)",
        "(setf *dired-sort* :date *dired-reverse* nil)",
        "(setf *dired-sort* (lambda (f) (dired-file-name f)))",
        "(setf *dired-sort* :name *dired-directories-first* t *dired-group* :kind)",
        "(setf *dired-group* :date)",
    ] {
        let page = draw(order);
        assert_eq!((rows()[0], rows().len()), (-2, 4), "{order}\n{page}");
    }
    let page = draw("(setf *dired-group* :kind)");
    let at = |what: &str| page.find(what).unwrap_or_else(|| panic!("no {what}:\n{page}"));
    assert!(at("..") < at("Folders  1"), "{page}");
    draw("(setf *dired-group* nil)");

    // Of no use to a filter, and there when nothing else is. The cursor goes to it
    // then, and back to the files with them.
    let page = draw("(setf *dired-filter* '(\"/work\" . \"zzz\"))");
    assert_eq!((rows(), cursor()), (vec![-2], -2), "{page}");
    assert!(page.contains("nothing matches · only zzz"), "{page}");
    draw("(setf *dired-filter* '(\"/work\" . \"*.txt\"))");
    assert_eq!((rows(), cursor()), (vec![-2, 5], 5));
    draw("(setf *dired-filter* nil *dired-omit* '(\"*\"))");
    assert_eq!(rows(), [-2]);
    draw("(setf *dired-omit* nil)");
    // Moved onto by hand, it is where the cursor stays.
    move_to(-2);
    draw("(setf *dired-reverse* t)");
    assert_eq!(cursor(), -2);
    draw("(setf *dired-reverse* nil)");

    // On it there is no file, and all of them are all but it.
    assert_eq!(ask("(list (dired-file) (dired-marked))"), "(NIL NIL)");
    assert_eq!(ask("(mapcar #'dired-file-name (dired-files))"), r#"("docs" "a.rs" "z.txt")"#);
    let marking = || rx.try_iter().filter_map(|c| if let EditorCommand::Dired(verb) = c { Some(verb) } else { None }).collect::<Vec<_>>();
    marking();
    ask("(dired-mark-when (constantly t))");
    ask("(dired-mark-when (lambda (file) (dired-match-p \"*\" file)) \"D\")");
    assert_eq!(marking(), ["mark-ids * 4 3 5", "mark-ids D 4 3 5"]);
    for command in ["(dired-open-externally)", "(dired-reveal)"] {
        let before = shared.lock().unwrap().messages.len();
        ask(command);
        let said = shared.lock().unwrap().messages[before..].join("\n");
        assert!(said.contains("no file on this line") && !said.contains("opened"), "{command}: {said}");
    }

    // An empty directory, in line with where the files would be.
    let column = |page: &str| page.lines().nth(3).unwrap().find("..").unwrap();
    let full = column(&page);
    put(&|l| {
        l.files.truncate(2);
        l.cursor = PageCursor::First;
    });
    let page = draw("nil");
    assert!(page.contains("empty"), "{page}");
    assert_eq!((rows(), cursor(), column(&page)), (vec![-2], -2, full), "{page}");
    put(&|l| l.files = files());

    // As a config has it: neither, or both once hidden files are shown.
    draw("(setf *dired-show-dots* nil)");
    assert_eq!(rows(), [4, 3, 5]);
    draw("(setf *dired-show-dots* t)");
    assert_eq!(rows(), [-1, -2, 4, 3, 5]);
    draw("(setf *dired-show-dots* :parent)");

    // A column of your own is about files and is not asked about it, unless it is
    // what the names are.
    let page = draw(
        "(progn (define-dired-column :shout (file) () \"Loud.\" (string-upcase (dired-file-name file)))
                (define-dired-column :no-dots (file) () \"Fails.\"
                  (if (dired-file-directory-p file) (error \"asked about ~a\" (dired-file-name file)) \"ok\"))
                (setf *dired-layouts* '((:name :shout :no-dots))))",
    );
    assert_eq!(page.lines().nth(3).unwrap().trim(), "..", "{page}");
    assert!(!shared.lock().unwrap().messages.iter().any(|m| m.contains("asked about ..")));
    let page = draw("(setf *dired-layouts* '((:shout)))");
    assert_eq!((page.lines().nth(3).unwrap().trim(), rows()[0]), ("..", -2), "{page}");

    // A page of your own: the one `docs/recipes.org` used to have has the files it
    // always had, and the one it has now has `..` too.
    let recipe = |rows: &str| {
        format!(
            "(setf *dired-page-function*
                (lambda (files)
                  (dired-arrange files)
                  (loop for file in {rows}
                        collect (list (dired-file-id file) \"  \"
                                      (list (dired-file-name file) :point t :face \"string\")))))"
        )
    };
    assert_eq!(draw(&recipe("(dired-files)")), "  docs\n  a.rs\n  z.txt");
    assert_eq!(draw(&recipe("(append (dired-dots) (dired-files))")), "  ..\n  docs\n  a.rs\n  z.txt");
    // One with a mistake in it is replaced by names, and `..` is no more a file.
    let page = draw("(setf *dired-page-function* (lambda (files) (declare (ignore files)) (error \"worse\")))");
    assert!(page.trim_start().starts_with("..\n") && !page.contains("  .\n"), "{page}");
    assert_eq!(ask("(mapcar #'dired-file-id (dired-files))"), "(3 4 5)");

    std::fs::remove_dir_all(&dir).unwrap();
}

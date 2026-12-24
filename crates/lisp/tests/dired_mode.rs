//! Dired's page: `runtime/modes/dired.lisp` over a listing.
//!
//! The files, the marks and the verbs are the application's and are tested in
//! `crates/app/src/dired.rs`. What is pinned here is the other half: what the
//! page says, that every knob a config has reaches it, and that a config with a
//! mistake in it still gets a page whose rows are its files. The listing is put
//! on the editor by hand, as the application does it.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{BufferKind, Editor, FileRow, HlKind, Listing, PageCursor, Shared};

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

/// The names on the page, top to bottom, without what is above them.
fn names(ed: &Editor) -> Vec<String> {
    (0..ed.buffer.len_lines())
        .filter(|&l| ed.buffer.row_key(l) != 0)
        .map(|l| {
            let text = ed.buffer.text.line(l).to_string();
            text.trim_start_matches(|c| " *D".contains(c)).split("  ").next().unwrap().trim_end().to_string()
        })
        .collect()
}

#[test]
fn a_listing_is_drawn_as_the_config_says_and_every_row_is_its_file() {
    let dir = std::env::temp_dir().join(format!("zemacs_dired_mode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("ZEMACS_RUNTIME", runtime(""));
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n(load {:?} :verbose nil :print nil)\n\
             (define-key \"dired\" \"s\" \"my-own-s\")\n\
             (handler-case (progn (load {:?} :verbose nil :print nil) (message \"ready\"))\n\
               (error (e) (message (format nil \"failed: ~a\" e))))\n",
            runtime("library.lisp"),
            runtime("modes/dired.lisp"),
        ),
    )
    .unwrap();
    let (_tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(_tx, shared.clone(), init);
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

    // What the application does: a buffer, a listing on the editor, a call.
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
            branch: Some("main".into()),
            concealed: 2,
            files: vec![
                file(1, "a.rs", 1_234, 30),
                file(2, "b.py", 2_500_000, 3 * 86_400 + 10),
                directory(3, "docs"),
                file(4, "notes.txt", 12, 400 * 86_400),
                directory(5, "src"),
            ],
            ..Default::default()
        };
    }

    // As shipped: where you are, what is in it, directories first, and each
    // file's size and date in words.
    let page = draw("nil");
    let lines: Vec<&str> = page.lines().collect();
    assert!(lines[0].contains("/ › work") && lines[0].contains("main"), "{page}");
    assert!(lines[1].contains("2 folders · 3 files · 2.5 MB · 2 hidden"), "{page}");
    assert_eq!(names(&shared.lock().unwrap()), ["docs", "src", "a.rs", "b.py", "notes.txt"]);
    assert!(lines[5].contains("1.2 KB  just now"), "{page}");
    assert!(lines[6].contains("2.5 MB  ") && lines[6].contains(" days ago"), "{page}");
    {
        let ed = shared.lock().unwrap();
        assert_eq!(ed.buffer.row_key(3), 3, "the first file is `docs'");
        assert_eq!(ed.buffer.cursor_line_col().0, 3, "and the cursor starts there");
        let icons = |name: &str| {
            let end = format!("/icons/{name}.svg");
            ed.buffer.overlays().iter().filter(|o| o.icon.as_deref().is_some_and(|i| i.ends_with(&end))).count()
        };
        assert_eq!((icons("folder"), icons("gear"), icons("python"), icons("text")), (2, 1, 1, 1));
        // A name is where the cursor rests, whatever is drawn before it.
        let col = ed.buffer.cursor_line_col().1;
        assert!(ed.buffer.text.line(3).to_string()[col..].starts_with("docs"));
    }

    // The order.
    draw("(setf *dired-sort* :size)");
    assert_eq!(names(&shared.lock().unwrap()), ["docs", "src", "b.py", "a.rs", "notes.txt"]);
    draw("(setf *dired-sort* :date *dired-directories-first* nil *dired-reverse* t)");
    assert_eq!(names(&shared.lock().unwrap())[0], "notes.txt");
    draw("(setf *dired-sort* (lambda (f) (length (dired-file-name f))) *dired-reverse* nil)");
    assert_eq!(names(&shared.lock().unwrap())[0], "notes.txt", "largest first for a number");
    draw("(setf *dired-sort* :name *dired-directories-first* t)");

    // Only some of them. What is left out is counted, and not among `dired-files'.
    let page = draw("(setf *dired-filter* '(\"/work\" . \"*.py !x\"))");
    assert_eq!(names(&shared.lock().unwrap()), ["b.py"]);
    assert!(page.contains("only *.py !x"), "{page}");
    assert_eq!(ask("(mapcar #'dired-file-name (dired-files))"), "(\"b.py\")");
    let page = draw("(setf *dired-filter* '(\"/elsewhere\" . \"zzz\") *dired-omit* '(\"*.txt\"))");
    assert!(!page.contains("notes.txt") && page.contains("3 hidden"), "a filter follows you, or omit fails:\n{page}");
    put(&|l| l.hidden = true);
    assert!(draw("nil").contains("notes.txt"), "`H' shows what is omitted");
    draw("(setf *dired-omit* nil)");

    // Marks and git are on the row and in the summary.
    put(&|l| {
        l.files[0].mark = Some('*');
        l.files[1].mark = Some('D');
        l.files[3].git = Some('M');
    });
    let page = draw("nil");
    assert!(page.contains("1 marked · 1 to delete"), "{page}");
    assert!(page.lines().any(|l| l.contains("notes.txt") && l.contains("  M  ")), "{page}");
    assert_eq!(ask("(mapcar #'dired-file-name (dired-marked))"), "(\"a.rs\")");

    // A directory opened in place has its files below it, further in.
    put(&|l| {
        l.files[4].open = true;
        let inside = FileRow { parent: 5, path: "/work/src/lib.rs".into(), ..file(6, "lib.rs", 5, 5) };
        l.files.push(inside);
    });
    let page = draw("nil");
    assert_eq!(names(&shared.lock().unwrap())[..3], ["docs", "src", "lib.rs"]);
    let column = |name: &str| page.lines().find(|l| l.contains(name)).unwrap().find(name).unwrap();
    assert_eq!(column("lib.rs"), column("src") + 3, "{page}");

    // Headings, with a directory's files still under it.
    let page = draw("(setf *dired-group* :kind)");
    let at = |what: &str| page.find(what).unwrap_or_else(|| panic!("no {what}:\n{page}"));
    assert!(at("Folders  2") < at("src") && at("src") < at("lib.rs") && at("lib.rs") < at("Code  2"), "{page}");
    assert!(at("Code  2") < at("Documents  1"), "{page}");
    draw("(setf *dired-group* nil)");

    // A column of your own, a type of your own, names that look as you say, a
    // line of your own, another layout.
    let page = draw(
        "(progn (define-dired-column :shout (file) (:align :right :face \"error\") \"Loud.\"
                  (string-upcase (dired-file-extension file)))
                (setf *dired-layouts* '((:shout :name)))
                (setf *dired-header* (list (lambda () '((\"my files\" :face \"accent\")))))
                (push (lambda (f) (when (search \"notes\" (dired-file-name f)) '(:face \"warning\"))) *dired-name-functions*))",
    );
    assert!(page.trim_start().starts_with("my files"), "{page}");
    assert!(page.lines().any(|l| l.trim() == ".RS a.rs"), "{page}");
    {
        let ed = shared.lock().unwrap();
        let line = (0..ed.buffer.len_lines()).find(|&l| ed.buffer.row_key(l) == 4).unwrap();
        let at = ed.buffer.row_start(line);
        let span = ed.buffer.highlights.iter().find(|s| s.start == at).expect("the name has a face");
        assert_eq!(span.kind, HlKind::Warning);
    }

    // A mistake in a config costs what it is in and says so; the files stay.
    let page = draw(
        "(progn (define-dired-column :broken (file) () \"Broken.\" (error \"oh no\"))
                (setf *dired-layouts* '((:broken :nonesuch :name))
                      *dired-header* '(dired-breadcrumbs no-such-function)))",
    );
    assert!(page.contains("/ › work") && page.contains("notes.txt"), "{page}");
    let page = draw("(setf *dired-page-function* (lambda (files) (declare (ignore files)) (error \"worse\")))");
    assert!(page.contains("notes.txt"), "{page}");
    assert_eq!(shared.lock().unwrap().buffer.row_key(0), 1);
    let messages = shared.lock().unwrap().messages.join("\n");
    for said in ["column :BROKEN: oh no", "no column :NONESUCH", "worse"] {
        assert!(messages.contains(said), "nobody was told {said:?}:\n{messages}");
    }

    // A window too narrow for everything keeps the names and drops from the right.
    let page = draw(
        "(progn (setf *dired-page-function* 'dired-page *dired-layouts* '((:mark :icon :name :git :permissions :size :date)))
                (%query \"window-width\" 0 0))",
    );
    assert!(page.contains("rw-r--r--") && page.contains("just now"), "{page}");
    shared.lock().unwrap().viewport_cols = 40;
    let page = draw("nil");
    assert!(page.contains("notes.txt") && !page.contains("just now"), "{page}");
    assert!(page.lines().skip(3).all(|l| l.chars().count() <= 40), "{page}");

    // A long name keeps its start and its end, and is whole in the text.
    let long = "the minutes of the meeting about the meeting.pdf";
    put(&|l| l.files[0].name = long.into());
    assert!(draw("nil").contains(long));
    assert!(shared.lock().unwrap().buffer.overlays().iter().any(|o| {
        o.display.as_deref().is_some_and(|d| d.starts_with("the min") && d.contains('…') && d.ends_with(".pdf"))
    }));

    // One in characters that take two columns is measured in columns, and leaves
    // every other name where it was.
    let wide = format!("{}.txt", "漢".repeat(29));
    put(&|l| l.files[0].name = wide.clone());
    let page = draw("nil");
    assert!(page.contains(&wide) && page.contains("notes.txt"), "{page}");
    {
        let ed = shared.lock().unwrap();
        let shown = ed.buffer.overlays().iter().find_map(|o| o.display.clone().filter(|d| d.contains('漢'))).unwrap();
        assert!(shown.ends_with("….txt") || shown.contains('…') && shown.ends_with(".txt"), "{shown}");
        assert!(zemacs_core::display::str_cells(&shown) <= 36, "{shown}");
    }

    // A look that fails for one file costs that file its look, and no name.
    let page = draw(
        "(push (lambda (f) (if (search \"notes\" (dired-file-name f)) (error \"bad look\") nil)) *dired-name-functions*)",
    );
    assert!(page.contains("notes.txt") && page.contains(&wide), "{page}");
    assert!(shared.lock().unwrap().messages.iter().any(|m| m.contains("bad look")));
    draw("(pop *dired-name-functions*)");

    // A page of nothing at all is drawn, and the next one is as well.
    assert_eq!(draw("(setf *dired-page-function* (lambda (files) (declare (ignore files)) nil))"), "");
    assert!(draw("(setf *dired-page-function* 'dired-page)").contains("notes.txt"));

    // Numbers a person reads.
    assert_eq!(
        ask("(mapcar #'dired-format-size '(0 999 1000 9949 9960 1500000 999960000 12000000000))"),
        r#"("0 B" "999 B" "1.0 KB" "9.9 KB" "10 KB" "1.5 MB" "1.0 GB" "12 GB")"#
    );
    assert_eq!(ask("(let ((*dired-date-format* :iso)) (dired-format-date (encode-universal-time 0 5 9 3 2 2024)))"), "\"2024-02-03 09:05\"");
    assert_eq!(ask("(list (dired-type '(1 0 \"X.TAR.GZ\" \"\" nil nil 0 nil 0)) (dired-type '(1 0 \"run\" \"\" nil nil 0 nil 493)))"),
        r#"(("archive" "warning" "Archives") ("terminal" "string" "Programs"))"#);

    // A letter you had bound yourself is still yours, and the others arrived.
    let keys = ask("(remove \"dired\" (key-bindings) :key #'first :test-not #'string=)");
    assert!(keys.contains(r#"("dired" "s" "my-own-s")"#) && keys.contains(r#"("dired" "f" "dired-filter")"#), "{keys}");
    std::fs::remove_dir_all(&dir).unwrap();
}

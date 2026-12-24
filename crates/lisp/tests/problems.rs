//! `] d` and `] e`, in `runtime/modes/problems.lisp`: which places they stop at.
//!
//! What a place looks like is `crates/core/src/links.rs`'s and tested there. This is
//! which of them are worth going to, in what order, and from which window.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Shared};

const PATIENCE: Duration = Duration::from_secs(30);

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            let ed = shared.lock().unwrap();
            let seen = &ed.messages[ed.messages.len().saturating_sub(8)..];
            panic!("timed out waiting for {what}; status={:?} last={seen:#?}", ed.status);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// FORM's value, printed. Tagged by a count, so no answer is an earlier one's.
fn value(shared: &Shared, lisp: &zemacs_lisp::Lisp, form: &str) -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let tag = format!("V{} ", N.fetch_add(1, Ordering::Relaxed));
    lisp.eval(format!(
        "(message (format nil \"{tag}~s\" (handler-case (progn {form}) (error (e) (format nil \"ERROR ~a\" e)))))"
    ));
    wait(shared, form, |ed| ed.messages.iter().find_map(|m| m.strip_prefix(tag.as_str()).map(String::from)))
}

const TRACEBACK: &str = "\
Traceback (most recent call last):
  File \"/usr/lib/python3.12/runpy.py\", line 1, in run
    go()
  File \"a.py\", line 9, in <module>
    main()
  File \"a.py\", line 4, in main
    f(1)
    ~^^^
  File \"DIR/b.py\", line 2, in f
    1 / 0
ZeroDivisionError: division by zero
b.py:1:3: warning: something else
gone.py:3: not there
b.py:1:3: note: said again
";

#[test]
fn the_places_a_program_complains_about_are_stepped_through_beside_its_output() {
    let dir = std::env::temp_dir().join(format!("zemacs_problems-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").canonicalize().unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n(defparameter *runtime-dir* #p\"{}/\")\n(load {:?} :verbose nil :print nil)\n\
             (load-runtime-modules)\n(message \"booted\")\n",
            runtime.display(),
            runtime.join("library.lisp"),
        ),
    )
    .unwrap();
    let (tx, rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    wait(&shared, "the init file", |ed| ed.messages.iter().any(|m| m == "booted").then_some(()));
    let v = |form: &str| value(&shared, &lisp, form);

    for (name, text) in [("a.py", "1\n2\n3\n4\n5\n6\n7\n8\n9\n"), ("b.py", "xyz\n1 / 0\n")] {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let path = |name: &str| dir.join(name).display().to_string();

    // --- what a server marked, in the buffer ------------------------------------
    {
        let mut ed = shared.lock().unwrap();
        ed.load("abc def\nghi\njkl\n", Some(dir.join("c.py")), Some("python".into()));
        ed.apply(EditorCommand::SetMode(zemacs_core::Mode::Normal));
    }
    v("(defun lsp-diagnostics (&optional path) (declare (ignore path))
         (list (list 1 4 1 \"bad\" nil nil nil nil) (list 2 0 4 \"unused\" nil nil nil t)
               (list 3 1 2 \"odd\" nil nil nil nil)))");
    assert_eq!(v("(goto-char 0) (next-problem) (point)"), "4");
    assert_eq!(v("(next-problem) (point)"), "13", "past what is only faint");
    assert_eq!(v("(next-problem) (point)"), "4", "and round");
    assert_eq!(v("(previous-problem) (point)"), "13");

    // --- what a program printed, in a pane below --------------------------------
    assert_eq!(v("(next-error) (car (last (messages)))"), "\"nothing has been built or run yet\"");
    let pane = {
        let mut ed = shared.lock().unwrap();
        ed.apply(EditorCommand::SplitWindow(zemacs_core::frame::Split::Rows));
        ed.apply(EditorCommand::CreateBuffer("*run*".into()));
        ed.apply(EditorCommand::SetMajorMode("terminal-output-mode".into()));
        let text = TRACEBACK.replace("DIR", &dir.display().to_string());
        let id = ed.buffer.id;
        ed.apply(EditorCommand::InsertAt(0, text));
        ed.buffer.directory = Some(dir.clone());
        id
    };
    let opened = || {
        let of = |c| match c {
            EditorCommand::OpenAt(place) => Some(place),
            _ => None,
        };
        rx.try_iter().filter_map(of).collect::<Vec<_>>()
    };
    eprintln!("{}", v("(list (buffer-info) (window-list) (%output-id) (%query \"output-places\" 0 0) (%output-places 0))"));
    v("(%terminal-exited \"*run*\" 1)");
    assert_eq!(v("(line-number)"), "9", "the pane is put on the first, which is where it went wrong");
    assert_eq!(v(&format!("(mapcar #'first (%output-places {pane}))")), "(9 14)", "one said twice is one");
    opened();

    assert_eq!(v("(goto-char 0) (output-open) (car (last (messages)))"), "\"no place in a file on this line\"");
    v("(goto-line 6) (output-open)");
    assert_eq!(opened(), [format!("{}:4", path("a.py"))]);
    assert_eq!(v("(second (find (window-id) (window-list) :key #'first))"), "\"c.py\"", "beside the output");

    // From the file, on from where that was.
    v("(next-error)");
    v("(next-error)");
    assert_eq!(opened(), [format!("{}:2", path("b.py")), format!("{}:1:3", path("b.py"))]);
    assert_eq!(v("(next-error) (car (last (messages)))"), "\"that was the last one\"");
    v("(previous-error)");
    assert_eq!(opened().len(), 1);
    assert_eq!(v("(buffer-name)"), "\"c.py\"", "and the keyboard never went to the pane");

    // --- a link in any text ------------------------------------------------------
    v("(defun browse-url (url) (message (format nil \"browse ~a\" url)))");
    assert_eq!(v("(follow-link \"https://a.b/c\") (car (last (messages)))"), "\"browse https://a.b/c\"");
    let gone = path("gone.py");
    assert_eq!(v(&format!("(follow-link \"{gone}:3\") (car (last (messages)))")), format!("\"no such file: {gone}\""));
    let _ = std::fs::remove_dir_all(&dir);
}

//! Reformatting on save, in `runtime/modes/ide.lisp`: what it must never do.
//!
//! The server here is the test: it is handed each request and answers when it
//! likes. So an answer can come after the text has changed, or while something is
//! being typed, and must then change nothing. What is saved is saved before any of
//! this starts, which is `crates/app`'s half and not looked at here.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Mode, Shared};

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

/// A session with a server that sorts imports and formats, whose requests pile up
/// in `*asked*` until `(answer METHOD RESULT)`.
const SERVER: &str = r#"
(defvar *asked* nil)
(defun rpc-request (conn method params callback)
  (declare (ignore conn params))
  (push (cons method callback) *asked*) nil)
(defun rpc-notify (conn method &optional params) (declare (ignore conn method params)) nil)
(defun answer (method result)
  (let ((r (assoc method *asked* :test #'string=)))
    (setf *asked* (remove r *asked*))
    (if r (progn (funcall (cdr r) result nil) :answered) :not-asked)))
(defun serve ()
  (setf *asked* nil)
  (let ((key (%lsp-key "python-mode" (%lsp-root-for (buffer-file-name)))))
    (setf (gethash key *lsp-sessions*)
          (list :conn 1 :service "python-mode" :mode "python-mode" :state :ready :sync :full
                :root (%lsp-root-for (buffer-file-name)) :opened (list (buffer-file-name))
                :capabilities (jobj "documentFormattingProvider" t
                                    "codeActionProvider" (jobj "codeActionKinds" (jarr "source.organizeImports.ruff")))))
    (setf (gethash (buffer-file-name) *lsp-shadow*) (buffer-string))
    t))
(defun edit (l0 c0 l1 c1 text)
  (jobj "range" (jobj "start" (jobj "line" l0 "character" c0) "end" (jobj "line" l1 "character" c1))
        "newText" text))
(remhash "python-mode" *lsp-companions*)
"#;

#[test]
fn a_file_is_reformatted_after_it_is_saved_and_only_if_nothing_has_happened_since() {
    let dir = std::env::temp_dir().join(format!("zemacs_ide_save-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("styled")).unwrap();
    std::fs::create_dir_all(dir.join("bare")).unwrap();
    let dir = dir.canonicalize().unwrap();
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").canonicalize().unwrap();
    let (init, server) = (dir.join("init.lisp"), dir.join("server.lisp"));
    std::fs::write(&server, format!("(in-package :zemacs)\n{SERVER}")).unwrap();
    std::fs::write(dir.join("styled/ruff.toml"), "").unwrap();
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n(defparameter *runtime-dir* #p\"{}/\")\n(load {:?} :verbose nil :print nil)\n\
             (load-runtime-modules)\n(load {server:?} :verbose nil :print nil)\n(message \"booted\")\n",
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

    const TEXT: &str = "import b\nimport a\nx  = [1,2]\nlast\n";
    let open = |path: &str| {
        let mut ed = shared.lock().unwrap();
        ed.load(TEXT, Some(dir.join(path)), Some("python".into()));
        ed.apply(EditorCommand::SetMode(Mode::Normal));
        drop(ed);
        assert_eq!(v("(python-mode-hook) (serve)"), "T");
    };
    let text = || shared.lock().unwrap().buffer.text.to_string();
    // Whether the image has asked for a save since this was last called.
    let saves = || rx.try_iter().filter(|c| matches!(c, EditorCommand::SaveFile(_))).count();
    let sorted = "(answer \"textDocument/codeAction\" (list (jobj \"title\" \"sort\" \"edit\" (jobj \"changes\"
                    (list (cons (lsp-path-uri (buffer-file-name)) (list (edit 0 0 2 0 (format nil \"import a~%import b~%\")))))))))";
    let formatted = "(answer \"textDocument/formatting\" (list (edit 2 1 2 3 \" \") (edit 2 8 2 8 \" \")))";

    // --- a project that has not said which formatter it uses is left alone ------
    open("bare/m.py");
    assert_eq!(v("(after-save-hook) (length *asked*)"), "0");
    assert_eq!(v("(set-format-on-save \"always\") (after-save-hook) (length *asked*)"), "1");
    assert_eq!(v("(set-format-on-save \"never\")"), "NIL");

    // --- one that has, in one undo, with point on what it was on ----------------
    open("styled/m.py");
    assert_eq!(v("(after-save-hook) (length *asked*)"), "0", "never is never");
    v("(set-format-on-save \"project\") (goto-char (search \"last\" (buffer-string)))");
    saves();
    assert_eq!(v(&format!("(after-save-hook) (list {sorted} (buffer-modified-p) {formatted})")), "(:ANSWERED NIL :ANSWERED)");
    assert_eq!(text(), "import a\nimport b\nx = [1, 2]\nlast\n");
    assert_eq!(v("(line-string)"), "\"last\"");
    assert_eq!(saves(), 1, "what came of it goes to the disk too");
    assert_eq!(v("(after-save-hook) (length *asked*)"), "0", "and that save does not start it again");
    assert_eq!(v("(undo) (buffer-string)"), format!("{TEXT:?}").replace("\\n", "\n"), "one undo");

    // --- an answer about a text that has changed since --------------------------
    assert_eq!(v(&format!("(after-save-hook) (goto-char 0) (insert \"# \") {sorted}")), ":ANSWERED");
    assert_eq!(v(formatted), ":NOT-ASKED");
    open("styled/n.py");
    assert_eq!(v(&format!("(after-save-hook) {sorted} (goto-char 0) (insert \"# \") {formatted}")), ":ANSWERED");
    assert_eq!(text(), format!("# {TEXT}"));

    // --- while something is being typed -----------------------------------------
    open("styled/o.py");
    assert_eq!(v("(after-save-hook) (length *asked*)"), "1");
    shared.lock().unwrap().apply(EditorCommand::SetMode(Mode::Insert));
    v(sorted);
    v(formatted);
    assert_eq!(text(), TEXT);

    // --- a server that takes its time -------------------------------------------
    open("styled/p.py");
    v("(after-save-hook)");
    std::thread::sleep(Duration::from_millis(4_100));
    v(sorted);
    v(formatted);
    assert_eq!(text(), TEXT);
    assert_eq!(saves(), 0);

    let _ = std::fs::remove_dir_all(&dir);
}

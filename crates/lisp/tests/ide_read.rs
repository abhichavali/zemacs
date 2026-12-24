//! What is drawn beside code from a server's answers, in `runtime/modes/ide-read.lisp`,
//! and the import that comes with an accepted completion, in `runtime/lsp.lisp`.
//!
//! The server is the test: it is handed each request and answers when it likes, so
//! that an answer can come after the cursor or the text has gone somewhere else.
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

const SERVER: &str = r#"
(defvar *asked* nil)
(defun rpc-request (conn method params callback)
  (declare (ignore conn params))
  (push (cons method callback) *asked*) nil)
(defun rpc-notify (conn method &optional params)
  (declare (ignore conn params))
  (push (list method) *asked*) nil)
(defun answer (method result)
  (let ((r (assoc method *asked* :test #'string=)))
    (setf *asked* (remove r *asked*))
    (if r (progn (funcall (cdr r) result nil) :answered) :not-asked)))
(defun asked (method) (count method *asked* :key #'car :test #'string=))
(defun at (line from &optional (to from))
  (jobj "start" (jobj "line" line "character" from) "end" (jobj "line" line "character" to)))
(defun uses (&rest places) (loop for (line from to) in places collect (jobj "range" (at line from to))))
(remhash "python-mode" *lsp-companions*)
(defun serve ()
  (setf *asked* nil)
  (let ((key (%lsp-key "python-mode" (%lsp-root-for (buffer-file-name)))))
    (setf (gethash key *lsp-sessions*)
          (list :conn 1 :service "python-mode" :mode "python-mode" :state :ready :sync :full
                :root (%lsp-root-for (buffer-file-name)) :opened (list (buffer-file-name))
                :completion t :resolves t :uses t :hints t :callers t))
    (setf (gethash (buffer-file-name) *lsp-shadow*) (buffer-string))
    t))
"#;

#[test]
fn what_a_server_says_is_shown_beside_the_code_it_is_still_about() {
    let dir = std::env::temp_dir().join(format!("zemacs_ide_read-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").canonicalize().unwrap();
    let init = dir.join("init.lisp");
    let server = dir.join("server.lisp");
    std::fs::write(&server, format!("(in-package :zemacs)\n{SERVER}")).unwrap();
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
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    wait(&shared, "the init file", |ed| ed.messages.iter().any(|m| m == "booted").then_some(()));
    let v = |form: &str| value(&shared, &lisp, form);
    let ask = |form: &str, want: &str| assert_eq!(v(form), want, "{form}");

    {
        let mut ed = shared.lock().unwrap();
        ed.load("import os\n\nside = 2\nprint(side)\nx\n", Some(dir.join("a.py")), Some("python".into()));
        ed.apply(EditorCommand::SetMode(Mode::Normal));
    }
    ask("(python-mode-hook) (serve)", "T");
    let marks = "(mapcar #'cdr (overlays-in 0 (point-max)))";

    // --- the other uses of a name ----------------------------------------------
    const USES: &str = "textDocument/documentHighlight";
    ask(&format!("(goto-char 12) (ide-uses-follow) (asked {USES:?})"), "1");
    // One question at a time, and an answer for where point no longer is asks again.
    ask(&format!("(goto-char 26) (ide-uses-follow) (asked {USES:?})"), "1");
    ask(&format!("(answer {USES:?} (uses '(2 0 4) '(3 6 10))) (list (asked {USES:?}) {marks})"), "(1 NIL)");
    ask(&format!("(answer {USES:?} (uses '(2 0 4) '(3 6 10))) {marks}"), "((11 15))");
    // Along the same name nothing is asked, and off it the marks go.
    ask(&format!("(goto-char 28) (ide-uses-follow) (list (asked {USES:?}) {marks})"), "(0 ((11 15)))");
    ask(&format!("(goto-char 10) (ide-uses-follow) (list (asked {USES:?}) {marks})"), "(0 NIL)");

    // --- types ------------------------------------------------------------------
    const HINTS: &str = "textDocument/inlayHint";
    ask(&format!("(ide-hints-follow) (asked {HINTS:?})"), "0");
    ask(&format!("(set-inlay-hints t) (ide-hints-follow) (ide-hints-follow) (asked {HINTS:?})"), "1");
    let hints = "(list (jobj \"position\" (jobj \"line\" 2 \"character\" 4) \"label\" \": int\" \"kind\" 1)
                       (jobj \"position\" (jobj \"line\" 3 \"character\" 6) \"label\" \"n=\" \"kind\" 2))";
    let notes = || {
        let ed = shared.lock().unwrap();
        ed.buffer.overlays().iter().filter_map(|o| Some((o.start, o.after.clone()?))).collect::<Vec<_>>()
    };
    v(&format!("(answer {HINTS:?} {hints})"));
    assert_eq!(notes(), [(19, "side: int".to_string())]);
    // Another text is asked about anew, and an answer about the old one is dropped.
    ask(&format!("(insert \" \") (ide-hints-follow) (insert \" \") (answer {HINTS:?} nil)"), ":ANSWERED");
    assert_eq!(notes().len(), 1);
    v("(set-inlay-hints nil) (ide-hints-follow)");
    assert_eq!(notes(), []);

    // --- what can be completed ---------------------------------------------------
    for (text, member) in [
        ("os.", "T"), ("p->", "T"), ("std::", "T"), ("f().", "T"), ("x1.", "T"),
        ("1.", "NIL"), ("..", "NIL"), (".", "NIL"), ("a >", "NIL"), ("a:", "NIL"), ("", "NIL"),
    ] {
        ask(&format!("(and (%lsp-member-p {text:?} {}) t)", text.len()), member);
    }
    // The server hears of the letter before it is asked what may follow it.
    ask(
        "(let ((all (mapcar #'string *after-change-functions*)))
           (< (position \"LSP-ENSURE\" all :test #'equal) (position \"LSP-COMPLETE-MAYBE\" all :test #'equal)))",
        "T",
    );
    ask(
        "(mapcar (lambda (i) (jget i \"label\"))
           (%lsp-completion-sorted (list (jobj \"label\" \"b\" \"sortText\" \"2\") (jobj \"label\" \"a\" \"sortText\" \"1\"))))",
        "(\"a\" \"b\")",
    );

    // --- and the import that goes with it -----------------------------------------
    let text = || shared.lock().unwrap().buffer.text.to_string();
    shared.lock().unwrap().apply(EditorCommand::SetMode(Mode::Insert));
    let accept = "(goto-char (1- (point-max)))
         (let ((item (jobj \"label\" \"Path\")))
           (setf *lsp-completion* (list :at (1- (point)) :path (buffer-file-name) :index 0
                                        :shown (list (list \"Path\" \"Path\" \"\" \"\" nil item))))
           (completion-show (1- (point)) 0) (completion-row) (completion-row \"Path\")
           (lsp-complete-accept))";
    let edit = "(jobj \"additionalTextEdits\"
                  (list (jobj \"range\" (at 0 0) \"newText\" (format nil \"from pathlib import Path~%\"))))";
    v(accept);
    // It comes while the next thing is being typed.
    v("(insert \"()\")");
    ask(&format!("(answer \"completionItem/resolve\" {edit})"), ":ANSWERED");
    let now = text();
    assert!(now.starts_with("from pathlib import Path\nimport os\n") && now.ends_with("Path()\n"), "{now}");
    ask("(= (point) (1- (point-max)))", "T");
    // Not where the text above has changed: its line numbers may be anywhere.
    let before = text();
    v("(insert (format nil \"~%x\"))");
    v(accept);
    v("(replace-region 0 4 \"FROM\")");
    v(&format!("(answer \"completionItem/resolve\" {edit})"));
    assert_eq!(text().matches("pathlib").count(), 1, "{before}");
    let _ = std::fs::remove_dir_all(&dir);
}

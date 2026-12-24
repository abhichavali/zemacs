//! Floating windows from Lisp, and the one the shipped runtime opens: Claude's.
//!
//! `open-float` puts a window over the panes on the buffer that is live, and
//! `float-window` takes the current one out of the tree and puts it back. What
//! a drag does is `frame.rs`'s, and tested there.
//!
//! The Claude window is a buffer whose text is its only state. An answer is
//! written into it a piece at a time while the next question is being typed
//! under it, so what is pinned is that neither touches the other, wherever the
//! conversation is and whether or not it is on screen. The agent is stood in for;
//! `scripts/test_claude.py` has the real one.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, Shared};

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

/// The shipped library and every module of it, as a config loads them.
fn boot(name: &str) -> (Shared, zemacs_lisp::Lisp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("zemacs_{name}-{}", std::process::id()));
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
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    wait(&shared, "the init file", |ed| ed.messages.iter().any(|m| m == "booted").then_some(()));
    let ed = shared.lock().unwrap();
    assert!(!ed.messages.iter().any(|m| m.contains("not loaded")), "{:#?}", ed.messages);
    drop(ed);
    (shared, lisp, dir)
}

#[test]
fn an_answer_arrives_above_the_question_being_typed() {
    let (shared, lisp, dir) = boot("floating_windows");
    let v = |form: &str| value(&shared, &lisp, form);

    shared.lock().unwrap().load("value = 1\nsecond\n", Some(dir.join("a.txt")), None);
    assert_eq!(v("(window-floating-p)"), "NIL");
    assert_eq!(v("(%do \"open-float\" nil 0 0) (list (window-floating-p) (length (window-list)) (buffer-name))"), "(T 2 \"a.txt\")");
    assert_eq!(v("(%do \"float-window\" nil 0 0) (list (window-floating-p) (length (window-list)))"), "(NIL 2)");
    assert_eq!(v("(delete-window) (length (window-list))"), "1");

    // --- the window, over the file it is about ------------------------------
    assert_eq!(v("(goto-char 12) (buffer-switch-hook) (claude-window) (list (window-floating-p) (buffer-name) (buffer-string) (point) (evil-state))"),
        "(T \"*ask-claude*\" \"\u{276f} \" 2 \"insert\")");
    // What `claude-send` does around the agent.
    v("(defun %claude-sdk-python () \"python\") (defun %claude-start () t)
       (defvar *asked* nil) (defvar *reply* nil)
       (defun rpc-request (conn method params callback) (declare (ignore conn method)) (setf *asked* params *reply* callback) 1)");
    v("(insert \"why?\") (claude-window-send)");
    assert_eq!(v("(buffer-string)"), "\"\u{276f} why?\n\n\n\n\u{276f} \"");
    let context = v("(jget *asked* \"context\")");
    assert!(context.contains("reply shown in: window") && context.contains("buffer: a.txt"), "{context}");
    assert!(context.contains("editable source: yes") && context.contains("line 2 of 3"), "{context}");

    // --- it streams in under a draft, which it leaves alone ------------------
    v("(insert \"and th\") (%claude-answer \"Because\")");
    v("(insert \"en\") (%claude-answer (format nil \"Because it~%~%\u{276f} is\"))");
    assert_eq!(v("(buffer-string)"), "\"\u{276f} why?\n\nBecause it\n\n\u{203a} is\n\n\u{276f} and then\"");
    assert_eq!(v("(= (point) (point-max))"), "T", "typing goes on where it was");

    // --- closed, it is kept up to date, and nothing is lost --------------------
    v("(claude-window-close) (funcall *reply* (jobj \"text\" \"Because.\") nil)");
    assert_eq!(v("(list (buffer-name) *claude-busy*)"), "(\"a.txt\" NIL)");
    assert_eq!(v("(claude-window) (buffer-string)"), "\"\u{276f} why?\n\nBecause.\n\n\u{276f} and then\"");
    v("(claude-window-send) (%claude-answer \"No.\")");
    assert_eq!(v("(buffer-string)"), "\"\u{276f} why?\n\nBecause.\n\n\u{276f} and then\n\nNo.\n\n\u{276f} \"");
    // The mark deleted: the last paragraph is still the draft, and stays.
    v("(delete-region (- (point-max) 2) (point-max)) (insert \"mine\") (%claude-answer \"No, it is not.\")");
    assert_eq!(v("(buffer-string)"), "\"\u{276f} why?\n\nBecause.\n\n\u{276f} and then\n\nNo, it is not.\n\nmine\"");
    assert_eq!(v("(funcall *reply* (jobj \"text\" \"No.\") nil) (claude-new) (buffer-string)"), "\"mine\"");

    let _ = std::fs::remove_dir_all(&dir);
}

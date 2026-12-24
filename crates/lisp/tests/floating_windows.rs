//! Floating windows from Lisp, and the one the shipped runtime opens: Claude's.
//!
//! `open-float` puts a window over the panes on the buffer that is live, and
//! `float-window` takes the current one out of the tree and puts it back. What
//! a drag does is `frame.rs`'s, and tested there.
//!
//! The Claude window is a buffer whose text is its only state. An answer is
//! written into it a piece at a time, over a line that says what Claude is doing,
//! while the next question is being typed under both, so what is pinned is that
//! neither touches the other, wherever the conversation is, whether or not it is on
//! screen, and whatever of its marks you have deleted. The agent is stood in for;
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
    // `❯` begins a question, and `⋯` the foot: the model, and what it is doing.
    let text = || shared.lock().unwrap().buffer.text.to_string();
    v("(setf *claude-model* \"m\")");
    assert_eq!(v("(goto-char 12) (buffer-switch-hook) (claude-window) (list (window-floating-p) (buffer-name) (= (point) (point-max)) (evil-state))"),
        "(T \"*ask-claude*\" T \"insert\")");
    assert_eq!(text(), "⋯ m\n\n❯ ");
    // What `claude-send` does around the agent.
    v("(defun %claude-ant () \"ant\") (defun %claude-start () t)
       (defvar *asked* nil) (defvar *reply* nil)
       (defun rpc-request (conn method params callback) (declare (ignore conn method)) (setf *asked* params *reply* callback) 1)");
    v("(insert \"why?\") (claude-window-send)");
    assert_eq!(text(), "❯ why?\n\n⋯ m · thinking…\n\n❯ ");
    let context = v("(jget *asked* \"context\")");
    assert!(context.contains("reply shown in: window") && context.contains("buffer: a.txt"), "{context}");
    assert!(context.contains("editable source: yes") && context.contains("line 2 of 3"), "{context}");
    assert_eq!(v("(jget *asked* \"model\")"), "\"m\"");
    assert_eq!(v("(mapcar #'overlay-position *claude-bands*)"), "((0 . 6))", "a band behind the question, and none behind the draft");

    // --- it streams in under a draft, which it leaves alone ------------------
    v("(insert \"and th\") (%claude-notify nil \"status\" (jobj \"text\" \"eval (x)\"))");
    assert_eq!(text(), "❯ why?\n\n⋯ m · eval (x)\n\n❯ and th");
    v("(%claude-notify nil \"say\" (jobj \"text\" \"Because\"))");
    v("(insert \"en\") (%claude-answer (format nil \"Because it~%~%\u{276f} is\"))");
    assert_eq!(text(), "❯ why?\n\nBecause it\n\n› is\n\n⋯ m · eval (x)\n\n❯ and then");
    assert_eq!(v("(= (point) (point-max))"), "T", "typing goes on where it was");
    assert_eq!(v("(claude-window-send) *claude-busy*"), "T", "one at a time: what you wrote waits");
    assert!(text().ends_with("❯ and then"));

    // --- closed, it is kept up to date, and nothing is lost --------------------
    v("(claude-window-close) (funcall *reply* (jobj \"text\" \"Because.\") nil)");
    assert_eq!(v("(list (buffer-name) *claude-busy*)"), "(\"a.txt\" NIL)");
    v("(claude-window)");
    assert_eq!(text(), "❯ why?\n\nBecause.\n\n⋯ m\n\n❯ and then");
    // Another model, from the list the agent answers with; the foot says which.
    v("(claude-model) (funcall *reply* (jobj \"models\" (jarr \"n\" \"o\")) nil)");
    v("(%prompt-reply *prompt-next-id* \"n\")");
    assert_eq!(text(), "❯ why?\n\nBecause.\n\n⋯ n\n\n❯ and then");
    v("(claude-window-send) (%claude-answer \"No.\")");
    assert_eq!(v("(jget *asked* \"model\")"), "\"n\"");
    assert_eq!(text(), "❯ why?\n\nBecause.\n\n❯ and then\n\nNo.\n\n⋯ n · thinking…\n\n❯ ");
    // The mark deleted: what is under the foot is still the draft, and stays.
    v("(delete-region (- (point-max) 2) (point-max)) (insert \"mine\") (%claude-answer \"No, it is not.\")");
    assert_eq!(text(), "❯ why?\n\nBecause.\n\n❯ and then\n\nNo, it is not.\n\n⋯ n · thinking…\n\nmine");
    // The foot too: the last paragraph is, and the foot comes back.
    v("(let ((foot (search \"\u{22ef}\" (buffer-string)))) (delete-region foot (- (point-max) 4))) (%claude-answer \"No, not that.\")");
    assert_eq!(text(), "❯ why?\n\nBecause.\n\n❯ and then\n\nNo, not that.\n\n⋯ n · thinking…\n\nmine");
    // The agent gone in the middle of it.
    v("(%claude-exit nil \"killed\")");
    assert_eq!(text(), "❯ why?\n\nBecause.\n\n❯ and then\n\nclaude: the agent stopped — killed\n\n⋯ n\n\nmine");
    v("(claude-new)");
    assert_eq!(text(), "⋯ n\n\nmine");
    assert_eq!(v("(claude-window-send) (first (first *claude-chat*))"), "\"mine\"");
    assert_eq!(text(), "❯ mine\n\n⋯ n · thinking…\n\n❯ ");
    // The buffer emptied, by a hand that wanted it so.
    v("(delete-region 0 (point-max)) (insert \"next\") (%claude-answer \"Yes.\") (%claude-answer \"Yes, all of it.\")");
    assert_eq!(text(), "Yes, all of it.\n\n⋯ n · thinking…\n\nnext");

    let _ = std::fs::remove_dir_all(&dir);
}

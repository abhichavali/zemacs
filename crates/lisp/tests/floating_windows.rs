//! Floating windows from Lisp, and the one the shipped runtime opens: Claude's.
//!
//! `open-float` puts a window over the panes on the buffer that is live, and
//! `float-window` takes the current one out of the tree and puts it back. What
//! a drag does is `frame.rs`'s, and tested there.
//!
//! The Claude window is a page round a box, and the text of the buffer is what is
//! being typed in that box and nothing else. An answer arrives a piece at a time while
//! the next question is being written, so what is pinned is that neither touches the
//! other, wherever the cursor is and whether or not the window is on screen. The agent
//! is stood in for; `claude_page.rs` has what the page looks like, and
//! `scripts/test_claude.py` the real agent.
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
    let draft = || shared.lock().unwrap().buffer.text.to_string();
    // The conversation as `SPC m z` has it: each question after a `❯`.
    let said = || v("(%claude-text)");
    v("(setf *claude-model* \"m\")");
    assert_eq!(v("(goto-char 12) (buffer-switch-hook) (claude-window) (list (window-floating-p) (buffer-name) (= (point) (point-max)) (evil-state))"),
        "(T \"*ask-claude*\" T \"insert\")");
    assert_eq!(draft(), "");
    // What `claude-send` does around the agent.
    v("(defun %claude-ant () \"ant\") (defun %claude-start () t)
       (defvar *asked* nil) (defvar *reply* nil)
       (defun rpc-request (conn method params callback) (declare (ignore conn method)) (setf *asked* params *reply* callback) 1)");
    v("(insert \"why?\") (claude-window-send)");
    assert_eq!((draft().as_str(), said().as_str()), ("", "\"❯ why?\n\""));
    let context = v("(jget *asked* \"context\")");
    assert!(context.contains("reply shown in: window") && context.contains("buffer: a.txt"), "{context}");
    assert!(context.contains("editable source: yes") && context.contains("line 2 of 3"), "{context}");
    assert_eq!(v("(jget *asked* \"model\")"), "\"m\"");

    // --- it streams in over a draft, which it leaves alone -------------------
    v("(insert \"and th\") (%claude-notify nil \"status\" (jobj \"text\" \"eval (x)\"))");
    v("(%claude-notify nil \"say\" (jobj \"text\" \"Because\"))");
    v("(insert \"en\") (%claude-notify nil \"say\" (jobj \"text\" (format nil \"Because it~%~%\u{276f} is\")))");
    assert_eq!(draft(), "and then");
    assert!(said().starts_with("\"❯ why?\n\nBecause it\n\n") && said().ends_with(" is\n\""), "{}", said());
    assert_eq!(v("(= (point) (point-max))"), "T", "typing goes on where it was");
    assert_eq!(v("(claude-window-send) *claude-busy*"), "T", "one at a time: what you wrote waits");
    assert_eq!(draft(), "and then");

    // --- closed, it is kept up to date, and nothing is lost --------------------
    v("(claude-window-close) (%claude-notify nil \"say\" (jobj \"text\" \"Because.\")) (funcall *reply* (jobj \"text\" \"Because.\") nil)");
    assert_eq!(v("(list (buffer-name) *claude-busy*)"), "(\"a.txt\" NIL)");
    assert_eq!(shared.lock().unwrap().buffer.text.to_string(), "value = 1\nsecond\n", "the file behind it is as it was");
    v("(claude-window)");
    assert_eq!((draft().as_str(), said().as_str()), ("and then", "\"❯ why?\n\nBecause.\n\""));
    // Another model, from the list the agent answers with.
    v("(claude-model) (funcall *reply* (jobj \"models\" (jarr \"n\" \"o\")) nil)");
    v("(%prompt-reply *prompt-next-id* \"n\")");
    assert_eq!(draft(), "and then", "choosing one is no answer to the box");
    v("(claude-window-send) (%claude-notify nil \"say\" (jobj \"text\" \"No.\"))");
    assert_eq!(v("(jget *asked* \"model\")"), "\"n\"");
    assert_eq!((draft().as_str(), said().as_str()), ("", "\"❯ why?\n\nBecause.\n\n❯ and then\n\nNo.\n\""));
    // The agent gone in the middle of it: what it said is kept, with what went wrong.
    v("(insert \"mine\") (%claude-exit nil \"killed\")");
    assert!(said().contains("No.") && said().contains("killed"), "{}", said());
    assert_eq!((draft().as_str(), v("*claude-busy*").as_str()), ("mine", "NIL"));
    v("(claude-new)");
    assert_eq!((draft().as_str(), v("*claude-chat*").as_str()), ("mine", "NIL"), "a new conversation keeps what is being written");
    v("(claude-window-send) (%claude-notify nil \"say\" (jobj \"text\" \"Yes, all of it.\"))");
    assert_eq!((draft().as_str(), said().as_str()), ("", "\"❯ mine\n\nYes, all of it.\n\""));

    // --- a file opened for the first time is what the next question is about ----
    v("(claude-window-close) (setf *claude-busy* nil)");
    shared.lock().unwrap().load("third\n", Some(dir.join("b.txt")), None);
    v("(point-moved-hook)");
    shared.lock().unwrap().load("fourth\n", Some(dir.join("c.txt")), None);
    // No hook ran for this one yet, and the window looks for itself.
    v("(claude-window) (insert \"which?\") (claude-window-send)");
    let context = v("(jget *asked* \"context\")");
    assert!(context.contains("buffer: c.txt"), "{context}");

    // --- an edit waiting in a window that goes away is asked about, once --------
    v("(defvar *answer* nil) (defun rpc-respond (conn id answer) (declare (ignore conn id)) (setf *answer* answer))");
    v("(%claude-confirm-edit nil 1 (jobj \"file\" \"/x/init.lisp\" \"old\" \"(a 1)\" \"new\" \"(a 2)\") (lambda (a) a))");
    shared.lock().unwrap().prompt = None;
    let asked = |ed: &Editor| ed.prompt.as_ref().map(|p| p.label.clone());
    assert_eq!(asked(&shared.lock().unwrap()), None, "the page asks");
    // `C-q', and not the window's own way out.
    v("(delete-window) (buffer-switch-hook)");
    let prompt = wait(&shared, "the question in a prompt", asked);
    assert!(prompt.contains("change init.lisp"), "{prompt}");
    let id = v("*prompt-next-id*");
    v("(buffer-switch-hook)");
    assert_eq!(v("*prompt-next-id*"), id, "asked again for every buffer");
    v("(%prompt-reply *prompt-next-id* \"yes\")");
    assert_eq!(v("(list *answer* *claude-confirm*)"), "(\"yes\" NIL)");

    let _ = std::fs::remove_dir_all(&dir);
}

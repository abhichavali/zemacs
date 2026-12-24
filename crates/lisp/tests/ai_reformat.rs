//! `ai-reformat`: what is sent, and what may be done with the answer.
//!
//! The model is told to move text about and change none of it. That is checked
//! and not trusted, so what is pinned is the check: an answer with the same
//! words is applied, as one undo; one with other words, or in code another
//! operator, is asked about; and one about text that has changed since is
//! dropped. The agent is stood in for; `scripts/test_claude.py` has the real one.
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
        "(message (let ((*print-pretty* nil)) (format nil \"{tag}~s\" (handler-case (progn {form}) (error (e) (format nil \"ERROR ~a\" e))))))"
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
fn only_an_answer_that_says_the_same_goes_in_unasked() {
    let (shared, lisp, dir) = boot("ai_reformat");
    let v = |form: &str| value(&shared, &lisp, form);
    let open = |text: &str, language: Option<&str>| shared.lock().unwrap().load(text, None, language.map(String::from));
    v("(defun %claude-sdk-python () \"python\") (defun %claude-start () t)
       (defvar *asked* nil) (defvar *reply* nil)
       (defun rpc-request (conn method params callback)
         (declare (ignore conn)) (setf *asked* (cons method params) *reply* callback) 1)
       (defun answer (text) (funcall *reply* (jobj \"text\" text) nil) (list (buffer-string) *asking*))
       (defvar *asking* nil)
       (defun completing-read (label candidates callback)
         (declare (ignore label candidates)) (setf *asking* callback))");

    // --- the same words, laid out ---------------------------------------------
    let ugly = "todo:  milk,eggs\n   bread\n";
    open(ugly, None);
    v("(goto-char 12) (ai-reformat)");
    assert_eq!(v("(list (car *asked*) (jget (cdr *asked*) \"text\"))"), format!("(\"reformat\" \"{ugly}\")"));
    assert_eq!(v("(answer (format nil \"todo:~%- milk~%- eggs~%- bread~%\"))"), "(\"todo:\n- milk\n- eggs\n- bread\n\" NIL)");
    assert_eq!(v("(char (buffer-string) (point))"), "#\\e", "point is still on the eggs");
    assert_eq!(v("(undo) (buffer-string)"), format!("\"{ugly}\""), "one undo");

    // --- other words are a question -----------------------------------------------
    v("(ai-reformat)");
    assert_eq!(v("(second (answer \"todo: milk, bread\")) (list (buffer-string) (functionp *asking*) (notice-shown-p))"), format!("(\"{ugly}\" T T)"));
    assert_eq!(v("(funcall *asking* \"no\") (list (buffer-string) (notice-shown-p))"), format!("(\"{ugly}\" NIL)"));
    v("(ai-reformat) (answer \"todo: milk, bread\")");
    assert_eq!(v("(funcall *asking* \"yes\") (buffer-string)"), "\"todo: milk, bread\"");
    assert_eq!(v("(%reformat-changes \"a b c d\" \"a x d\" nil)"), "(\"b c\" \"x\")");
    assert_eq!(v("(%reformat-changes \"a b\" \"a b b\" nil)"), "(\"\" \"b\")");
    // In code a mark is as much of the text as a word.
    assert_eq!(v("(list (%reformat-changes \"x=a+b\" \"x = a - b\" nil) (%reformat-changes \"x=a+b\" \"x = a - b\" t) (%reformat-changes \"x=a+b\" \"x = a + b\" t))"),
        "(NIL (\"+\" \"-\") NIL)");

    // --- typed in since: the answer is about text that is gone ----------------
    v("(setf *asking* nil) (ai-reformat) (insert \"more \")");
    let typed = v("(buffer-string)");
    assert_eq!(v("(answer (format nil \"todo:~%milk, bread\"))"), format!("({typed} NIL)"));

    // --- a selection is its whole lines, and nothing else is sent ----------------
    open("keep  this\na,b\nc,d\nand  this\n", None);
    v("(goto-char 12)");
    {
        let mut ed = shared.lock().unwrap();
        for c in ['v', 'j'] {
            for cmd in ed.handle_key(zemacs_core::Key::Char(c)) {
                ed.apply(cmd);
            }
        }
    }
    assert_eq!(v("(ai-reformat) (list (jget (cdr *asked*) \"text\") (evil-state))"), "(\"a,b\nc,d\" \"normal\")");
    assert_eq!(v("(answer (format nil \"a, b~%c, d\"))"), "(\"keep  this\na, b\nc, d\nand  this\n\" NIL)");

    let _ = std::fs::remove_dir_all(&dir);
}

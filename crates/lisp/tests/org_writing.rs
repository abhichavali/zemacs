//! Writing an org document without writing org: the `/` menu, `@`, and the commands
//! behind them (`runtime/modes/org-writing.lisp`), typed as a person types them.
//!
//! It is `*completion-sources*` too, which is how the two get into the popup that
//! language servers fill everywhere else (`runtime/lsp.lisp`).
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Key, Mode, Shared};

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
            panic!(
                "timed out waiting for {what}; status={:?} last={seen:#?} text:\n{}",
                ed.status, ed.buffer.text
            );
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

/// Stand in for the application's main loop: hand every pending hook to the image.
fn pump(shared: Shared, lisp: Arc<zemacs_lisp::Lisp>) {
    std::thread::spawn(move || loop {
        let hooks = std::mem::take(&mut shared.lock().unwrap().pending_hooks);
        for hook in hooks {
            lisp.eval(format!(
                "(let ((h (find-symbol {:?} :zemacs))) (when (and h (fboundp h)) (funcall h)))",
                hook.to_uppercase()
            ));
        }
        std::thread::sleep(Duration::from_millis(2));
    });
}

/// The shipped library and every module of it, as a config loads them, and no LaTeX.
fn boot(name: &str) -> (Shared, Arc<zemacs_lisp::Lisp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("zemacs_{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").canonicalize().unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n(defparameter *runtime-dir* #p\"{}/\")\n(load {:?} :verbose nil :print nil)\n\
             (load-runtime-modules)\n(setf *org-latex-auto* nil)\n(message \"booted\")\n",
            runtime.display(),
            runtime.join("library.lisp"),
        ),
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = Arc::new(zemacs_lisp::spawn(tx, shared.clone(), init));
    wait(&shared, "the init file", |ed| ed.messages.iter().any(|m| m == "booted").then_some(()));
    let ed = shared.lock().unwrap();
    assert!(!ed.messages.iter().any(|m| m.contains("not loaded")), "{:#?}", ed.messages);
    drop(ed);
    pump(shared.clone(), lisp.clone());
    (shared, lisp, dir)
}

/// Open `text` as an org file of its own, and wait until it is drawn.
fn open(shared: &Shared, lisp: &zemacs_lisp::Lisp, dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    {
        let mut ed = shared.lock().unwrap();
        ed.view.wrap_cols = 80;
        ed.load(text, Some(path), Some("org".into()));
        ed.apply(EditorCommand::SetMode(Mode::Normal));
        ed.apply(EditorCommand::MoveTo(0));
    }
    let deadline = Instant::now() + PATIENCE;
    while value(shared, lisp, "(and (minor-mode-p 'org-document) t)") != "T" {
        assert!(Instant::now() < deadline, "org-document never came on");
    }
    value(shared, lisp, "(org-document-refresh)");
}

/// Keys through the real `handle_key`, with what only the image can do handed to it.
fn feed(shared: &Shared, lisp: &zemacs_lisp::Lisp, keys: &[Key]) {
    let mut forms = Vec::new();
    {
        let mut ed = shared.lock().unwrap();
        for &key in keys {
            for cmd in ed.handle_key(key) {
                match cmd {
                    EditorCommand::CallLisp(form) => forms.push(form),
                    other => ed.apply(other),
                }
            }
        }
    }
    for form in forms {
        lisp.eval(form);
    }
}

fn type_text(shared: &Shared, lisp: &zemacs_lisp::Lisp, text: &str) {
    feed(shared, lisp, &text.chars().map(Key::Char).collect::<Vec<_>>());
}

fn text(shared: &Shared) -> String {
    shared.lock().unwrap().buffer.text.to_string()
}

/// Wait for the popup to be up with `first` at the head of it.
fn popup(shared: &Shared, first: &str) {
    wait(shared, first, |ed| {
        let c = ed.completion()?;
        c.rows.first()?.split('\t').nth(1).filter(|l| *l == first).map(|_| ())
    });
}

#[test]
fn a_document_is_written_without_spelling_its_markup() {
    let (shared, lisp, dir) = boot("org_writing");
    let v = |form: &str| value(&shared, &lisp, form);
    // The application runs this hook when it sees that the text has changed. Its forms
    // are done by the time `v` has an answer, so each key finds the last one dealt with.
    let typed = |s: &str| {
        type_text(&shared, &lisp, s);
        v("(after-change-hook)");
    };
    let key = |k: Key| {
        feed(&shared, &lisp, &[k]);
        v("(after-change-hook)");
    };

    // --- a theorem, by the start of its name ---------------------------------
    open(&shared, &lisp, &dir, "a.org", "First.\n");
    feed(&shared, &lisp, &[Key::Char('o'), Key::Enter]);
    typed("/the");
    popup(&shared, "Theorem");
    key(Key::Enter);
    typed("It holds.");
    assert_eq!(text(&shared), "First.\n\n#+begin_theorem\nIt holds.\n#+end_theorem\n");
    key(Key::Esc);

    // --- and a reference to it, which gives it a name --------------------------
    // Enter on the empty last line of the theorem is what leaves it.
    feed(&shared, &lisp, &[Key::Char('G'), Key::Char('o'), Key::Enter]);
    typed("By @theo");
    popup(&shared, "Theorem 1");
    key(Key::Enter);
    let after = text(&shared);
    assert_eq!(
        after,
        "First.\n\n#+name: thm-it-holds\n#+begin_theorem\nIt holds.\n#+end_theorem\n\nBy [[thm-it-holds]]\n"
    );
    key(Key::Esc);

    // An address is not a reference, and a fraction is not a menu.
    typed("a");
    typed(" me@th 1/th");
    v("(point)");
    assert!(shared.lock().unwrap().completion().is_none());
    key(Key::Esc);

    // --- a comment: put beside a paragraph, answered, dealt with --------------
    open(&shared, &lisp, &dir, "b.org", "A claim.\n\nAfter.\n");
    v("(org-comment)");
    typed("Why?");
    assert_eq!(text(&shared), "A claim.\n\n#+begin_comment\nWhy?\n#+end_comment\n\nAfter.\n");
    key(Key::Esc);
    v("(org-resolve-comment)");
    assert!(text(&shared).contains("#+begin_comment :resolved\n"));
    v("(org-resolve-comment)");
    assert!(text(&shared).contains("#+begin_comment\n"));

    // --- one kind of block made another, and none ----------------------------
    v("(goto-char (search-forward \"Why\" 0)) (%org-rename-block (%org-block-at (point)) \"lemma\")");
    assert_eq!(text(&shared), "A claim.\n\n#+begin_lemma\nWhy?\n#+end_lemma\n\nAfter.\n");
    v("(goto-char (search-forward \"Why\" 0)) (org-unwrap)");
    assert_eq!(text(&shared), "A claim.\n\nWhy?\n\nAfter.\n");

    // --- a footnote, after the last word of the line and not inside it --------
    v("(goto-char 0) (goto-char (1- (line-end)))");
    v("(org-insert-footnote)");
    typed("Not proved.");
    assert_eq!(text(&shared), "A claim.[fn:1]\n\nWhy?\n\nAfter.\n\n[fn:1] Not proved.\n");
    key(Key::Esc);

    // --- a caption ------------------------------------------------------------
    open(&shared, &lisp, &dir, "c.org", "[[file:one.png]]\n");
    v("(org-caption)");
    typed("The curve.");
    key(Key::Enter);
    typed("Next.");
    assert_eq!(text(&shared), "#+caption: The curve.\n[[file:one.png]]\n\nNext.\n");
    key(Key::Esc);

    // --- a title --------------------------------------------------------------
    open(&shared, &lisp, &dir, "d.org", "Words.\n");
    v("(org-insert-title)");
    typed("My paper");
    assert_eq!(text(&shared), "#+title: My paper\n#+author: \n#+date: \n\nWords.\n");
    key(Key::Esc);

    // --- a table, cell by cell ------------------------------------------------
    open(&shared, &lisp, &dir, "e.org", "|  |  |\n|--+--|\n|  |  |\n");
    v("(set-evil-state \"insert\") (goto-char 2)");
    typed("a");
    key(Key::Tab);
    typed("b");
    key(Key::Tab);
    typed("1");
    key(Key::Tab);
    typed("2");
    key(Key::Tab);
    assert_eq!(text(&shared), "| a | b |\n|---+---|\n| 1 | 2 |\n|   |   |\n");
    let _ = std::fs::remove_dir_all(&dir);
}

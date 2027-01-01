//! An org file drawn as the document it is: what `org-parse` reads out of one, and
//! what `runtime/modes/org-document.lisp` puts on the screen for it.
//!
//! What a line looks like is asked of the editor (`drawn`), the way the renderer
//! asks, and not of the overlays: which of them say so is nobody's business here.
//! The reading itself has its own tests in `crates/syntax/src/org_doc.rs`.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::sync::Arc;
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

/// Line `n` as it is drawn, or `None` for one that is not. Blanks at the ends are
/// where it is put and are left out.
fn drawn(shared: &Shared, n: usize) -> Option<String> {
    let ed = shared.lock().unwrap();
    let line = ed.drawn_line(n - 1)?;
    Some(line.replace('\u{a0}', " ").trim().to_string())
}

const PAPER: &str = "\
#+title: On curves
#+author: Ada Example
#+options: num:t
#+bibliography: refs.bib

#+begin_abstract
We bound it.
#+end_abstract

* Results
:PROPERTIES:
:CUSTOM_ID: res
:END:
See \\eqref{eq:a}, [[thm-main]], [[fig-one]], [cite:@knuth84] and \\eqref{eq:none}.

\\begin{equation}
\\label{eq:a}
x = y
\\end{equation}

#+name: thm-main
#+begin_theorem Main
It holds.
#+end_theorem

#+begin_comment Ada
Is this so?
#+end_comment

#+caption: The curve.
#+name: fig-one
[[file:one.png]]

#+caption: Errors.
| N | Error |
|---+-------|
| 10 | 0.5 |
| 2000 | 0.25 |

#+begin_src python :results output
print(1)
#+end_src
";

fn line_of(text: &str, start: &str) -> usize {
    text.lines().position(|l| l.starts_with(start)).unwrap() + 1
}

#[test]
fn an_org_file_is_drawn_as_the_document_it_is() {
    let (shared, lisp, dir) = boot("org_document");
    let v = |form: &str| value(&shared, &lisp, form);
    std::fs::write(
        dir.join("refs.bib"),
        "@book{knuth84, author = {Donald E. Knuth}, title = {The {\\TeX}book}, year = 1984}\n",
    )
    .unwrap();
    open(&shared, &lisp, &dir, "paper.org", PAPER);
    let at = |start: &str| line_of(PAPER, start);
    let line = |start: &str| drawn(&shared, at(start));
    let some = |s: &str| Some(s.to_string());

    // --- org-parse -----------------------------------------------------------
    assert_eq!(
        v("(mapcar #'first (first (org-parse)))"),
        "(:SETTING :SETTING :SETTING :SETTING :BLOCK :HEADING :DRAWER :EQUATION :BLOCK :BLOCK :FIGURE :TABLE :BLOCK)"
    );
    assert_eq!(
        v("(mapcar (lambda (l) (list (first l) (third l))) (second (org-parse)))"),
        "((\"*Results\" \"1\") (\"#res\" \"1\") (\"thm-main\" \"1\") (\"fig-one\" \"1\") (\"eq:a\" \"1\"))"
    );

    // --- the front, and what is not drawn ------------------------------------
    assert_eq!(line("#+title"), some("On curves"));
    assert_eq!(line("#+author"), some("Ada Example"));
    for hidden in ["#+end_abstract", ":PROPERTIES:", ":CUSTOM_ID:", ":END:", "#+name: thm-main", "#+end_theorem"] {
        assert_eq!(line(hidden), None, "{hidden} is not drawn");
    }

    // --- blocks --------------------------------------------------------------
    assert_eq!(line("#+begin_abstract"), some("Abstract"));
    assert_eq!(line("#+begin_theorem"), some("Theorem 1 (Main)"));
    assert_eq!(line("#+begin_comment"), some("Comment · Ada"));
    assert_eq!(line("#+begin_src"), some("python"));
    {
        let ed = shared.lock().unwrap();
        let boxed = |start: &str| {
            let from = ed.buffer.line_start(at(start) - 1);
            ed.buffer.overlays_on(from, from).iter().any(|o| o.panel.is_some())
        };
        assert!(boxed("It holds.") && boxed("Is this so?") && boxed("We bound it."));
        assert!(!boxed("See "));
    }

    // --- references ----------------------------------------------------------
    assert_eq!(line("* Results"), some("1  Results"));
    assert_eq!(line("See "), some("See (1), Theorem 1, Figure 1, (Knuth, 1984) and (??)."));
    // RET on one goes to it, from any mode's idea of where the cursor is on it.
    v("(goto-char (search-forward \"thm-main\" 0)) (org-open-at-point)");
    assert_eq!(v("(line-string)"), "\"#+begin_theorem Main\"");
    // How it is spelled is one command away, and gone again when it is left.
    v("(goto-char (search-forward \"eqref\" 0)) (org-edit-source)");
    assert!(line("See ").unwrap().starts_with("See \\eqref{eq:a}, Theorem 1"));
    v("(goto-char 0) (org-document-appear)");
    assert!(line("See ").unwrap().starts_with("See (1), "));

    // --- a caption, a table --------------------------------------------------
    assert_eq!(line("#+caption: The curve."), some("Figure 1. The curve."));
    assert_eq!(line("#+caption: Errors."), some("Table 1. Errors."));
    let row = |start: &str| {
        let ed = shared.lock().unwrap();
        ed.drawn_line(at(start) - 1).unwrap().replace('\u{a0}', " ")
    };
    // Figures end where the ones over them do, and nothing says `|`.
    let (short, long) = (row("| 10"), row("| 2000"));
    assert_eq!(short.chars().count(), long.chars().count());
    assert!(!long.contains('|'));
    assert_eq!(short.find("10").unwrap() + 2, long.find("2000").unwrap() + 4);

    // One wider than the page has its widest columns cut, and stays in its columns.
    let wide = format!("| a | {} |\n|--+--|\n| 1 | two |\n", "long words ".repeat(20).trim());
    open(&shared, &lisp, &dir, "wide.org", &wide);
    let head = drawn(&shared, 1).unwrap();
    assert!(head.ends_with('…') && head.starts_with("a   long words"), "{head}");
    assert!(head.chars().count() <= 80, "{head}");
    // The row being typed in is all there.
    v("(set-evil-state \"insert\") (goto-char 2) (org-document-appear)");
    assert!(drawn(&shared, 1).unwrap().ends_with("long words"));
    v("(set-evil-state \"normal\") (goto-char (point-max)) (org-document-appear)");
    assert!(drawn(&shared, 1).unwrap().ends_with('…'));

    // An edit lays out the table it is in and no other, and leaves what a whole redraw
    // would: in a file of eighty tables the others were a tenth of a second a key.
    let tables = "| a | b |\n| 1 | 2 |\n\n* See\n\n#+caption: Two\n#+name: two\n| c | d |\n| 3 | 4 |\n\nAs [[two]].\n\n| e | [[two]] |\n| 5 | 6 |\n";
    open(&shared, &lisp, &dir, "tables.org", tables);
    v("(defvar *rows* nil) (let ((f (fdefinition '%look-table-rows))) \
         (setf (fdefinition '%look-table-rows) (lambda (beg &rest more) (push beg *rows*) (apply f beg more)))) \
       (defun sights () (sort (mapcar (lambda (o) (format nil \"~s\" (list* (second o) (third o) (overlay-get (first o) :org-doc)))) \
                                      (%org-doc-overlays)) #'string<))");
    let edit = |form: &str, laid: &str| {
        // The first drawing with point here, which is not what is being looked at.
        v(&format!("{form} (%org-document-draw nil) (setf *rows* nil)"));
        v("(insert \"9\") (org-document-note-change) (setf *t-laid* (length *rows*) *t-was* (sights))");
        assert_eq!(v("*t-laid*"), laid, "{form}");
        assert_eq!(v("(org-document-note-change) (length *rows*)"), laid, "drawn twice for one text");
        assert_eq!(v("(org-document-refresh) (equal *t-was* (sights))"), "T", "{form}");
    };
    v("(defvar *t-laid* nil) (defvar *t-was* nil)");
    // In a table: that one, and the one whose reference may have another number.
    edit("(goto-char (+ 3 (search-forward \"| 1\" 0)))", "2");
    edit("(goto-char (+ 3 (search-forward \"| 3\" 0)))", "2");
    // In a heading, where the table left last is laid out as nobody is in it.
    edit("(goto-char (+ 5 (search-forward \"* See\" 0)))", "1");
    edit("(goto-char (+ 3 (search-forward \"| 5\" 0)))", "1");
    // A table gone and put back is drawn again.
    edit("(let ((text (buffer-string))) (replace-region 0 12 \"\") (org-document-note-change) (replace-region 0 (point-max) text)) (goto-char (+ 3 (search-forward \"| 1\" 0)))", "2");
    open(&shared, &lisp, &dir, "paper.org", PAPER);

    // --- its source ----------------------------------------------------------
    v("(goto-char (search-forward \"print\" 0)) (org-edit-source)");
    assert_eq!(line("#+begin_src"), some("#+begin_src python :results output"));
    v("(goto-char 0) (org-document-appear)");
    assert_eq!(line("#+begin_src"), some("python"));
    v("(org-toggle-source)");
    assert_eq!(line("#+title"), some("#+title: On curves"));
    assert_eq!(line(":CUSTOM_ID:"), some(":CUSTOM_ID: res"));
    v("(org-toggle-source)");
    // By the mode's hook, which is run a moment after the mode is turned on.
    let title = at("#+title") - 1;
    wait(&shared, "the file drawn again", |ed| (ed.drawn_line(title)?.trim() == "On curves").then_some(()));

    // Drawing it all changed not a letter of the file.
    assert_eq!(shared.lock().unwrap().buffer.text.to_string(), PAPER);
    let _ = std::fs::remove_dir_all(&dir);
}

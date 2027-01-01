//! What an overlay can say about how text is drawn, beyond a colour and a face: from
//! `overlay-put` to the field the renderer reads, and to where the cursor may be.
//! `overlays.rs` has the older properties, and the ones that are only a handle's.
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

#[test]
fn an_overlay_hides_frames_places_and_measures() {
    let (shared, lisp, dir) = boot("overlay_looks");
    let v = |form: &str| value(&shared, &lisp, form);
    {
        let mut ed = shared.lock().unwrap();
        ed.view.wrap_cols = 40;
        ed.load("one two\nthree\nfour five\n", None, None);
        ed.apply(EditorCommand::SetMode(Mode::Normal));
    }
    v("(defvar *o* (make-overlay 0 3))");
    let field = |put: &str, ok: fn(&zemacs_core::Overlay) -> bool| {
        v(put);
        assert!(ok(&shared.lock().unwrap().buffer.overlays()[0]), "{put}");
    };
    use zemacs_core::{Align, Hide, HlKind, ImagePlace, Intangible, Panel};
    field("(overlay-put *o* 'underline t)", |o| o.underline);
    field("(overlay-put *o* 'underline nil)", |o| !o.underline);
    field("(overlay-put *o* 'strike t)", |o| o.strike);
    field("(overlay-put *o* 'line-rule t)", |o| o.line_rule);
    field("(overlay-put *o* 'line-rule nil)", |o| !o.line_rule);
    field("(overlay-put *o* 'line-bar \"accent\")", |o| o.line_bar == Some(HlKind::Accent));
    field("(overlay-put *o* 'badge \"keyword\")", |o| o.badge == Some(HlKind::Keyword));
    field("(overlay-put *o* 'badge nil)", |o| o.badge.is_none());
    field("(overlay-put *o* 'wave 'error)", |o| o.wave == Some(HlKind::Error));
    field("(overlay-put *o* 'wave nil)", |o| o.wave.is_none());
    field("(overlay-put *o* 'align 'center)", |o| o.align == Some(Align::Center));
    field("(overlay-put *o* 'align 'right)", |o| o.align == Some(Align::Right));
    field("(overlay-put *o* 'align nil)", |o| o.align.is_none());
    field("(overlay-put *o* 'hang 2)", |o| o.hang == Some(2));
    field("(overlay-put *o* 'hang nil)", |o| o.hang.unwrap_or(0) == 0);
    field("(overlay-put *o* 'panel \"keyword\")", |o| o.panel == Some(Panel { face: HlKind::Keyword, bar: true }));
    field("(overlay-put *o* 'panel '(\"keyword\"))", |o| o.panel == Some(Panel { face: HlKind::Keyword, bar: false }));
    field("(overlay-put *o* 'panel nil)", |o| o.panel.is_none());
    field("(overlay-put *o* 'priority 7)", |o| o.priority == 7);
    field("(overlay-put *o* 'image-place 'under)", |o| o.place == ImagePlace::Under);
    field("(overlay-put *o* 'image-place 'above)", |o| o.place == ImagePlace::Above);
    field("(overlay-put *o* 'image-place nil)", |o| o.place == ImagePlace::In);
    field("(overlay-put *o* 'intangible 'atom)", |o| o.intangible == Intangible::Atom);
    field("(overlay-put *o* 'intangible t)", |o| o.intangible == Intangible::Yes);

    // The cursor does not rest in it, once the form that put it there is done...
    assert_eq!(v("(goto-char 1) (point)"), "1", "within the form it is where it was put");
    assert_eq!(v("(point)"), "3");
    // ...and what a form writes in there goes where the form was.
    v("(goto-char 1) (insert \"X\")");
    assert_eq!(v("(line-string)"), "\"oXne two\"");
    v("(replace-region 1 2 \"\") (overlay-put *o* 'intangible nil)");

    // Lines that are not drawn, and `j` stepping over them.
    v("(delete-overlay *o*)");
    v("(setf *o* (make-overlay 8 13))");
    field("(overlay-put *o* 'hide 'with-above)", |o| o.hide == Hide::WithAbove);
    field("(overlay-put *o* 'hide t)", |o| o.hide == Hide::Yes);
    v("(goto-char 0)");
    {
        let mut ed = shared.lock().unwrap();
        for cmd in ed.handle_key(Key::Char('j')) {
            ed.apply(cmd);
        }
    }
    assert_eq!(v("(line-string)"), "\"four five\"");
    v("(delete-overlay *o*)");

    // How wide text is drawn, which is not how long it is.
    assert_eq!(v("(drawn-width 0 7)"), "7");
    v("(overlay-put (make-overlay 0 3) 'display \"1\")");
    assert_eq!(v("(drawn-width 0 7)"), "5");
    // What is on the screen, from the line it starts at.
    assert_eq!(v("(first (window-text))"), "0");
    let _ = std::fs::remove_dir_all(&dir);
}

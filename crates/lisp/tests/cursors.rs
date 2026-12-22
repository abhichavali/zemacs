//! Several cursors, from Lisp: `(cursors)` says where they are, `set-cursors`
//! says where they should be, and accepting a completion finishes the word at
//! every one that was typing it.
//!
//! What a key does at each of them is `crates/core/src/evil/tests/cursors.rs`.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Mode, Shared};

const PATIENCE: Duration = Duration::from_secs(20);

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

/// Evaluate `form` and answer with what it printed, tagged so that an earlier
/// answer cannot be taken for this one.
fn says(shared: &Shared, lisp: &zemacs_lisp::Lisp, tag: &str, form: &str) -> String {
    lisp.eval(format!("(message (format nil \"{tag}: ~s\" {form}))"));
    wait(shared, form, |ed| {
        ed.messages.iter().find_map(|m| m.strip_prefix(&format!("{tag}: ")).map(String::from))
    })
}

fn runtime(file: &str) -> String {
    std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").join(file))
        .unwrap_or_else(|e| panic!("runtime/{file} must exist: {e}"))
        .display()
        .to_string()
}

#[test]
fn lisp_reads_and_places_the_cursors_and_completes_at_each() {
    let dir = std::env::temp_dir().join(format!("zemacs_cursors-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let init = dir.join("init.lisp");
    let load = |f: &str| format!("(load {:?} :verbose nil :print nil)\n", runtime(f));
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n{}{}{}{}(message \"cursors test init loaded\")\n",
            load("library.lisp"),
            load("modes/modes.lisp"),
            load("rpc.lisp"),
            load("lsp.lisp"),
        ),
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    wait(&shared, "the init file", |ed| {
        ed.messages.iter().any(|m| m == "cursors test init loaded").then_some(())
    });
    {
        let mut ed = shared.lock().unwrap();
        ed.load("λ get\nx get\nother\n", None, None);
    }

    assert_eq!(says(&shared, &lisp, "one", "(cursors)"), "(0)");
    lisp.eval("(set-cursors '(10 4 14))".into());
    assert_eq!(says(&shared, &lisp, "three", "(cursors)"), "(10 4 14)", "point first");
    assert_eq!(says(&shared, &lisp, "point", "(point)"), "10");

    // A popup over the word at point, accepted: both words that say `get` are
    // finished, the third cursor's line is left as it is, and one undo takes
    // it back.
    shared.lock().unwrap().apply(EditorCommand::SetMode(Mode::Insert));
    lisp.eval(
        "(progn (set-cursors '(11 5 14))
                (setf *lsp-completion*
                      (list :at 8 :index 0 :shown (list (list \"get_λ\" nil nil nil nil))))
                (completion-show 8 0)
                (completion-row \"get_λ\")
                (lsp-complete-accept))"
            .into(),
    );
    wait(&shared, "the word finished at both", |ed| {
        (ed.buffer.text.to_string() == "λ get_λ\nx get_λ\nother\n").then_some(())
    });
    assert_eq!(says(&shared, &lisp, "after", "(cursors)"), "(15 7 18)");
    lisp.eval("(undo)".into());
    wait(&shared, "one undo for both", |ed| {
        (ed.buffer.text.to_string() == "λ get\nx get\nother\n").then_some(())
    });

    lisp.eval("(set-cursors nil)".into());
    assert_eq!(says(&shared, &lisp, "none", "(length (cursors))"), "1");
    let _ = std::fs::remove_dir_all(&dir);
}

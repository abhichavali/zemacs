//! What Claude may ask of the image, and the setting it shipped beside.
//!
//! `runtime/modes/claude.lisp` hands the model three things: evaluate a string,
//! reload the config, and ask the user before an edit of it. The reload is
//! `%load-file-checked` (the file is read whole before any of it runs, and an
//! error carries its line), which has its own test; the evaluation is the one
//! with logic in it, and its contract is what the agent's whole loop leans on —
//! every form is evaluated, what was printed comes back ahead of the last
//! value, and an error of either kind (the reader's or the evaluator's) comes
//! back as text beginning `ERROR:` rather than escaping into the handler that
//! called it, where it would cost the model its answer.
//!
//! The confirm step's diff is pinned too: the notice shows the *tail* of text
//! taller than its 14 rows, which for an uncut diff would hide the lines being
//! removed, so `%claude-diff` keeps five lines a side and says how many it cut.
//!
//! `set-line-spacing` is pinned here too because it is a `%do` verb with no
//! other test: the `defun` in the shim, the arm in `command_for` and the clamp
//! in `Editor::apply` are three places that can each be right alone.
//!
//! The agent process itself is not started — that needs the application's
//! drain and an HTTP server. `scripts/test_claude.py` runs it end to end in the
//! real editor against a fake Messages API (`ANTHROPIC_BASE_URL`).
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

fn runtime(file: &str) -> String {
    std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").join(file))
        .unwrap_or_else(|e| panic!("runtime/{file} must exist: {e}"))
        .display()
        .to_string()
}

#[test]
fn claude_gets_values_printed_output_and_errors_back_as_text() {
    let dir = std::env::temp_dir().join(format!("zemacs_claude-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        format!(
            r#"(in-package :zemacs)
(defparameter *runtime-dir* #p"{}/")
(load {:?} :verbose nil :print nil)
(load {:?} :verbose nil :print nil)
(load {:?} :verbose nil :print nil)
(set-line-spacing 130)
(set-line-spacing 999)
(message (format nil "CLAUDE-EVAL ~s"
                 (list (%claude-eval "(princ \"hi\") (+ 1 2)")
                       (%claude-eval "(car 1")
                       (%claude-eval "(no-such-function)"))))
(message (format nil "CLAUDE-DIFF ~s" (%claude-diff (format nil "1~%2~%3~%4~%5~%6~%7") "new")))
"#,
            runtime(""),
            runtime("library.lisp"),
            runtime("rpc.lisp"),
            runtime("modes/claude.lisp"),
        ),
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let _lisp = zemacs_lisp::spawn(tx, shared.clone(), init);

    let said = wait(&shared, "the three evaluations", |ed| {
        ed.messages.iter().find(|m| m.starts_with("CLAUDE-EVAL")).cloned()
    });
    assert!(said.contains(r#""hi3""#), "printed output, then the last value: {said}");
    assert_eq!(said.matches("ERROR:").count(), 2, "a reader error and an undefined function: {said}");

    let diff = wait(&shared, "the diff", |ed| {
        ed.messages.iter().find(|m| m.starts_with("CLAUDE-DIFF")).cloned()
    });
    assert!(diff.contains("- 5") && !diff.contains("- 6"), "five removed lines at most: {diff}");
    assert!(diff.contains("and 2 more") && diff.ends_with("+ new\""), "the cut counted, then the new text: {diff}");

    // 999 is clamped, not refused: the last write wins and lands on the ceiling.
    wait(&shared, "line spacing clamped to 200", |ed| {
        (ed.settings.line_spacing == 200).then_some(())
    });
    let _ = std::fs::remove_dir_all(&dir);
}

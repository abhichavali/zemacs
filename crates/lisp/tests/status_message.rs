//! `status-message`: the status line without the log.
//!
//! `message` shows its text and appends it to `Editor::messages`, which is
//! `*Messages*` and also what `--control` streams as `message` events. The
//! transient twin must do the first and not the second, or a stream's progress
//! line floods the log — and `wait_for_message` in `scripts/zemacs_ctl.py`
//! would start matching progress it was never meant to see.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::time::{Duration, Instant};

use zemacs_core::{Editor, Shared};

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

#[test]
fn a_status_message_is_shown_and_never_logged() {
    let dir = std::env::temp_dir().join(format!("zemacs_status_message-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        r#"(in-package :zemacs)
(message "STATUS-LOGGED")
(dotimes (i 50) (status-message (format nil "progress ~d" i)))
"#,
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);

    wait(&shared, "the last progress line", |ed| (ed.status == "progress 49").then_some(()));
    {
        let ed = shared.lock().unwrap();
        assert!(ed.messages.iter().any(|m| m == "STATUS-LOGGED"));
        assert!(!ed.messages.iter().any(|m| m.starts_with("progress")), "{:#?}", ed.messages);
    }

    // NIL clears the status line, as `(message "")` does.
    lisp.eval("(status-message nil)".into());
    wait(&shared, "the status line to clear", |ed| ed.status.is_empty().then_some(()));
    let _ = std::fs::remove_dir_all(&dir);
}

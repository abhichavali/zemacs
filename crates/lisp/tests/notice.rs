//! The notice: a floating box of prose the image puts up and takes down.
//!
//! Pins the Lisp half end to end — `notice-show`, `notice-hide` and the
//! `notice-shown-p` reader in the shim, the `notice` arm in `command_for` and
//! its arm in `Editor::apply`. The one piece of logic is the split: the title
//! travels in the same string as the text, cut at its *character* length, so a
//! title that is not ASCII is the case that would cut a codepoint in half if
//! the arm counted bytes.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::time::{Duration, Instant};

use zemacs_core::{Editor, Notice, Shared};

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
fn a_notice_goes_up_with_its_title_and_comes_down_again() {
    let dir = std::env::temp_dir().join(format!("zemacs_notice-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        r#"(in-package :zemacs)
(message (format nil "NOTICE-BEFORE ~s" (notice-shown-p)))
(notice-show (format nil "first line~%second line") "Ünïcode τitle")
(message (format nil "NOTICE-UP ~s" (notice-shown-p)))
"#,
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);

    wait(&shared, "the reader, before and after", |ed| {
        ed.messages.iter().any(|m| m == "NOTICE-UP T").then_some(())
    });
    assert!(shared.lock().unwrap().messages.iter().any(|m| m == "NOTICE-BEFORE NIL"));
    assert_eq!(
        shared.lock().unwrap().notice,
        Some(Notice { title: "Ünïcode τitle".into(), text: "first line\nsecond line".into(), code: false }),
    );

    // A second show replaces the first whole; no title is an empty one.
    lisp.eval(r#"(notice-show "streamed further")"#.into());
    wait(&shared, "the replacement", |ed| {
        (ed.notice == Some(Notice { title: String::new(), text: "streamed further".into(), code: false })).then_some(())
    });

    // A diff says it is code, and the renderer keeps its columns.
    lisp.eval(r#"(notice-show "- old" "Diff" t)"#.into());
    wait(&shared, "the diff", |ed| {
        (ed.notice == Some(Notice { title: "Diff".into(), text: "- old".into(), code: true })).then_some(())
    });

    lisp.eval(r#"(progn (notice-hide) (message (format nil "NOTICE-DOWN ~s" (notice-shown-p))))"#.into());
    wait(&shared, "the notice to come down", |ed| {
        ed.messages.iter().any(|m| m == "NOTICE-DOWN NIL").then_some(())
    });
    assert!(shared.lock().unwrap().notice.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

//! `load-new-build` asks for a restart only when there is something to restart
//! into, and `switch-buffer-id` reaches a buffer by id.
//!
//! The Lisp half of the restart: `new-build-p` answers NIL in a process whose
//! binary has not changed since it started (this test's), so a bare
//! `(load-new-build)` says so and sends nothing, while `(load-new-build t)`
//! sends `EditorCommand::Restart` to the app. And `switch-buffer-id`, which a
//! restart uses to run each restored buffer's mode hook in that buffer, lands
//! on the buffer with that id rather than on a place in the switcher list.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Shared};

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

fn says(shared: &Shared, tag: &str) -> String {
    wait(shared, tag, |ed| ed.messages.iter().rev().find(|m| m.starts_with(tag)).cloned())
}

#[test]
fn load_new_build_restarts_only_into_a_changed_binary_unless_told_to() {
    let runtime = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime"))
        .expect("runtime/ must exist");
    let init = std::env::temp_dir().join(format!("zemacs_new_build-{}.lisp", std::process::id()));
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n(load {:?} :verbose nil :print nil)\n(message \"new build test init loaded\")\n",
            runtime.join("library.lisp").display().to_string(),
        ),
    )
    .unwrap();
    let (tx, rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init.clone());
    wait(&shared, "the init file", |ed| {
        ed.messages.iter().any(|m| m == "new build test init loaded").then_some(())
    });

    lisp.eval(r#"(message (format nil "NEWP ~s" (new-build-p)))"#.into());
    assert_eq!(says(&shared, "NEWP"), "NEWP NIL", "this test's binary has not been rebuilt under it");

    lisp.eval("(load-new-build)".into());
    says(&shared, "load-new-build: the binary has not changed");
    assert!(
        !rx.try_iter().any(|c| matches!(c, EditorCommand::Restart)),
        "nothing to restart into, so nothing is sent"
    );

    lisp.eval("(load-new-build t)".into());
    let deadline = Instant::now() + PATIENCE;
    loop {
        if rx.try_iter().any(|c| matches!(c, EditorCommand::Restart)) {
            break;
        }
        assert!(Instant::now() < deadline, "(load-new-build t) must send Restart to the app");
        std::thread::sleep(Duration::from_millis(5));
    }

    // Two buffers; the first is reached by its id, not by where it sits.
    lisp.eval(r#"(progn (create-buffer "one") (create-buffer "two") (message "MADE"))"#.into());
    says(&shared, "MADE");
    let one = {
        let ed = shared.lock().unwrap();
        assert_eq!(ed.buffer.name(), "two");
        let id = ed.buffers().find(|b| b.name() == "one").expect("buffer one").id;
        id
    };
    lisp.eval(format!(
        r#"(progn (%do "switch-buffer-id" nil {one} 0) (message (format nil "LIVE ~a" (buffer-name))))"#
    ));
    assert_eq!(says(&shared, "LIVE"), "LIVE one");

    let _ = std::fs::remove_file(&init);
}

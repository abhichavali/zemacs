//! Reloading a config is checked before it is run, and an error names its line.
//!
//! `%load-file-checked` in `runtime/library.lisp` is what `reload-config`,
//! `%eval-file` and `%claude-load-config` share. It pins four things:
//!
//!   1. A file that does not *read* — an unclosed form, a stray `)` — applies
//!      none of its forms, not even the ones above the slip, and the report
//!      names the line. Before, LOAD had already run everything above it.
//!   2. A form that *signals* stops the file there and names that form's line
//!      and head; the form below it does not run. `refresh-commands` still
//!      runs, so a command the failed file did define reaches M-x.
//!   3. The syntax check does not pin `*package*`: a file that defines a
//!      package and uses `pkg::sym` further down reads and runs.
//!   4. `%claude-load-config` answers `"ok"` or `"ERROR: ..."` with the line.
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

/// The first message starting with `tag`, waited for.
fn said(shared: &Shared, tag: &str) -> String {
    wait(shared, tag, |ed| ed.messages.iter().find(|m| m.starts_with(tag)).cloned())
}

fn runtime(file: &str) -> String {
    std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").join(file))
        .unwrap_or_else(|e| panic!("runtime/{file} must exist: {e}"))
        .display()
        .to_string()
}

#[test]
fn a_config_that_does_not_read_applies_nothing_and_an_error_names_its_line() {
    let dir = std::env::temp_dir().join(format!("zemacs_reload-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fixture = |name: &str, text: &str| {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        p.display().to_string()
    };
    let unclosed = fixture(
        "unclosed.lisp",
        "(set-tab-width 7)\n(defparameter *reload-probe* t)\n;; a comment above it\n(defun broken ()\n  (message \"x\")\n",
    );
    let stray = fixture("stray.lisp", "(set-tab-width 7)\n\n(set-tab-width 6))\n");
    let signals = fixture(
        "signals.lisp",
        "(set-tab-width 8)\n(defun reload-probe-command () 1)\n\n;; the third form signals\n(no-such-function-here 1 2)\n(set-tab-width 3)\n",
    );
    let good = fixture(
        "good.lisp",
        "(defpackage :reload-probe-pkg (:use :cl))\n(in-package :reload-probe-pkg)\n(defun answer () 5)\n(in-package :zemacs)\n(set-tab-width (reload-probe-pkg::answer))\n",
    );

    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        format!(
            r#"(in-package :zemacs)
(defparameter *runtime-dir* #p"{}/")
(load {:?} :verbose nil :print nil)
(load {:?} :verbose nil :print nil)
(load {:?} :verbose nil :print nil)
(set-tab-width 4)
(message "BOOTED")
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
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    said(&shared, "BOOTED");
    let tab = |shared: &Shared| shared.lock().unwrap().settings.tab_width;
    let load = |tag: &str, path: &str| {
        lisp.eval(format!(
            "(progn (setf *config-file* (pathname {path:?})) \
                    (message (format nil \"{tag} ~a\" (%claude-load-config))))"
        ));
    };

    // 1. An unclosed form four lines down: the two forms above it never ran.
    load("UNCLOSED", &unclosed);
    let m = said(&shared, "UNCLOSED");
    assert!(m.starts_with("UNCLOSED ERROR:") && m.contains("line 4"), "the defun's own line, not the comment's: {m}");
    assert!(m.contains("nothing applied"), "{m}");
    assert_eq!(tab(&shared), 4, "the (set-tab-width 7) above the slip must not have run");
    lisp.eval("(message (format nil \"PROBE ~a\" (boundp '*reload-probe*)))".into());
    assert_eq!(said(&shared, "PROBE"), "PROBE NIL");

    load("STRAY", &stray);
    let m = said(&shared, "STRAY");
    assert!(m.starts_with("STRAY ERROR:") && m.contains("line 3") && m.contains("parenthesis"), "{m}");
    assert!(!m.contains("string-input stream"), "ECL's stream preamble is cut: {m}");
    assert_eq!(tab(&shared), 4);

    // 2. The third form signals: its line and head are named, the form below
    // it does not run, and M-x still learns what the file defined.
    load("SIGNALS", &signals);
    let m = said(&shared, "SIGNALS");
    assert!(m.starts_with("SIGNALS ERROR: signals.lisp line 5 (no-such-function-here), the forms above"), "{m}");
    assert_eq!(tab(&shared), 8, "the first form ran and the one after the error did not");
    assert!(
        shared.lock().unwrap().commands.iter().any(|c| c == "reload-probe-command"),
        "refresh-commands must run after a failed reload"
    );

    // 3 and 4. A file that makes its own package reads, runs, and is "ok".
    load("GOOD", &good);
    assert_eq!(said(&shared, "GOOD"), "GOOD ok");
    assert_eq!(tab(&shared), 5);

    // `reload-config` is the same function, reporting in the status line.
    lisp.eval(format!("(progn (setf *config-file* (pathname {signals:?})) (reload-config))"));
    wait(&shared, "reload-config's report", |ed| {
        ed.messages.iter().any(|m| m.starts_with("signals.lisp line 5 (no-such-function-here),")).then_some(())
    });
    let _ = std::fs::remove_dir_all(&dir);
}

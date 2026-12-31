//! The tabs from Lisp: what the shipped pages are called in them, that a file has
//! dired's icon, and that each command does the thing its name says.
//!
//! Which buffers have a tab and how two of a name are told apart is
//! `crates/core/src/tabs.rs`'s, and tested there. What is pinned here is the table in
//! `runtime/modes/tabs.lisp` and the way down from it: a mode renamed on one side only
//! is a tab that says `*leetcode*` again, and nothing else notices.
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
        "(message (format nil \"{tag}~s\" (handler-case (progn {form}) (error (e) (format nil \"ERROR ~a\" e)))))"
    ));
    wait(shared, form, |ed| ed.messages.iter().find_map(|m| m.strip_prefix(tag.as_str()).map(String::from)))
}

/// The shipped library and every module of it, as a config loads them.
fn boot(name: &str) -> (Shared, zemacs_lisp::Lisp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("zemacs_{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").canonicalize().unwrap();
    // Where the shipped icons are looked for, which the app says and this has to.
    std::env::set_var("ZEMACS_RUNTIME", &runtime);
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
fn a_tab_is_called_what_its_page_is_and_its_commands_move_between_them() {
    let (shared, lisp, dir) = boot("tabs");
    let v = |form: &str| value(&shared, &lisp, form);
    let strip = || {
        let mut ed = shared.lock().unwrap();
        ed.sync_tabs();
        let (tabs, at) = (ed.tabs(ed.frame()), ed.buffer.id);
        let mark = |t: &zemacs_core::tabs::Tab| format!("{}{}", t.label, if t.buffer == at { "*" } else { "" });
        tabs.iter().map(mark).collect::<Vec<_>>().join(" ")
    };
    // The tab of the current buffer, as its label and the file its icon is in.
    let here = || {
        let ed = shared.lock().unwrap();
        let t = ed.tab(&ed.buffer);
        let icon = t.icon.as_deref().and_then(|p| Path::new(p).file_stem()?.to_str());
        (t.label.clone(), icon.unwrap_or("none").to_string())
    };
    let is = |label: &str, icon: &str| (label.to_string(), icon.to_string());

    // --- what a page is called -------------------------------------------------
    for (buffer, mode, label, icon) in [
        ("*leetcode*", "leetcode-page-mode", "LeetCode", "puzzle"),
        ("magit: /a/long/path", "magit-status-mode", "Magit", "git"),
        ("magit-log: path", "magit-log-mode", "Log", "git"),
        ("*debug*", "fundamental-mode", "Debugger", "bug"),
        ("*debug-console*", "fundamental-mode", "Console", "terminal"),
        ("*ask-claude*", "fundamental-mode", "Claude", "chat"),
    ] {
        v(&format!("(progn (create-buffer {buffer:?}) (set-major-mode {mode:?}))"));
        assert_eq!(here(), is(label, icon), "{buffer} in {mode}");
    }
    // One a config adds, by mode, and with no label its own name without the stars.
    v("(add-tab-type \"probe-mode\" nil :icon \"book\")");
    v("(progn (create-buffer \"*my probe*\") (set-major-mode \"probe-mode\"))");
    assert_eq!(here(), is("My probe", "book"));

    // --- files, and moving between them ----------------------------------------
    {
        let mut ed = shared.lock().unwrap();
        let ids: Vec<_> = ed.buffers().map(|b| b.id).collect();
        for id in ids {
            let i = ed.buffers().position(|b| b.id == id);
            ed.kill_buffer(i.unwrap_or(0));
        }
        for name in ["a.py", "b.rs", "c.zzz"] {
            ed.load("text\n", Some(dir.join(name)), None);
        }
    }
    assert_eq!(here(), is("c.zzz", "file"));
    assert_eq!(strip(), "a.py b.rs c.zzz*");
    let run = |command: &str| {
        assert_eq!(v(&format!("({command})")), "NIL");
        strip()
    };
    assert_eq!(run("next-tab"), "a.py* b.rs c.zzz");
    assert_eq!(here(), is("a.py", "python"));
    assert_eq!(run("previous-tab"), "a.py b.rs c.zzz*");
    assert_eq!(run("previous-tab"), "a.py b.rs* c.zzz");
    assert_eq!(run("move-tab-left"), "b.rs* a.py c.zzz");
    assert_eq!(run("move-tab-right"), "a.py b.rs* c.zzz");
    assert_eq!(run("close-tab").replace('*', ""), "a.py c.zzz");

    // --- something unsaved is asked about first --------------------------------
    v("(insert \"x\")");
    let before = strip();
    lisp.eval("(close-tab)".into());
    wait(&shared, "the question", |ed| ed.prompt.as_ref().map(|_| ()));
    assert_eq!(strip(), before);

    // --- and the keys are bound where nothing else was --------------------------
    for (keys, command) in [("g t", "next-tab"), ("g T", "previous-tab")] {
        let row = format!("(\"normal\" {keys:?} {command:?})");
        assert_ne!(v(&format!("(member '{row} (key-bindings) :test #'equal)")), "NIL", "{row}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

//! The commands that move windows: every one there is by name, what each verb
//! under them does to the frame, and that `SPC w` reaches the ones it should.
//!
//! Where things land is `frame/moving.rs`'s, and tested there. What is pinned here
//! is the way down to it: the name, the verb and the signs of its two numbers,
//! any of which can be wrong alone and look like a key that does nothing.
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
fn the_window_commands_move_the_window_they_say() {
    let (shared, lisp, dir) = boot("window_commands");
    let v = |form: &str| value(&shared, &lisp, form);
    // The focused window's rectangle, in a frame nothing has drawn.
    let at = || {
        let ed = shared.lock().unwrap();
        let f = ed.frame();
        let r = f.panes(f.area).into_iter().find(|p| p.window == f.current).unwrap().rect;
        (r.x, r.y, r.w, r.h)
    };
    let run = |command: &str| {
        assert_eq!(v(&format!("({command})")), "NIL");
        at()
    };

    shared.lock().unwrap().load("text\n", Some(dir.join("a.txt")), None);
    let all = at();
    // Not through `v`, whose answer goes to the status line as well.
    lisp.eval("(window-dock-left)".into());
    wait(&shared, "the refusal", |ed| (ed.status == "this pane is the only one").then_some(()));
    assert_eq!(at(), all);

    // --- panes: focus and docking by direction --------------------------------
    v("(split-window-right)");
    let right = at();
    let left = run("window-focus-left");
    assert!(left.0 < right.0 && left.2 < all.2);
    assert_eq!(run("window-focus-right"), right);
    assert_eq!(run("window-move-left"), left, "a pane trades places and keeps the keyboard");
    let top = run("window-dock-top");
    let bottom = run("window-dock-bottom");
    assert_eq!((top.1, top.2, bottom.2), (0, all.2, all.2));
    assert!(bottom.1 > 0);
    assert!(run("window-taller").3 > bottom.3);
    assert!(run("window-shorter").3 == bottom.3);
    assert_eq!(run("window-focus-above"), top);
    assert_eq!(run("window-swap"), bottom);
    assert_eq!(run("window-dock-right"), right);
    assert!(run("window-wider").2 > right.2);
    assert_eq!(run("window-balance"), right);
    assert_eq!(run("window-maximize"), all);
    assert_eq!(run("window-maximize"), right);

    // --- a float -----------------------------------------------------------------
    v("(%do \"float-window\" nil 0 0)");
    let f = at();
    assert_eq!(v("(window-floating-p)"), "T");
    assert!(run("window-move-left").0 < f.0 && run("window-move-down").1 > f.1);
    assert_eq!((run("window-move-right").0, run("window-move-up").1), (f.0, f.1));
    assert!(run("window-narrower").2 < f.2);
    let corner = run("window-dock-top-left");
    assert_eq!((v("(window-floating-p)"), corner.0, corner.1), ("NIL".into(), 0, 0));
    for (command, side) in [("top-right", (1, 0)), ("bottom-left", (0, 1)), ("bottom-right", (1, 1))] {
        let r = run(&format!("window-dock-{command}"));
        assert_eq!((r.0 > 0, r.0 + r.2 == all.2), (side.0 == 1, side.0 == 1), "{command}: {r:?}");
        assert!(r.1 + r.3 == all.3 || side.1 == 0, "{command}: {r:?}");
    }

    // --- any buffer in one, by name -------------------------------------------
    v("(float-buffer)");
    v("(%prompt-reply *prompt-next-id* \"*scratch*\")");
    assert_eq!(v("(list (window-floating-p) (buffer-name))"), "(T \"*scratch*\")");
    v("(select-window 0)");
    assert_eq!(v("(progn (next-float) (buffer-name))"), "\"*scratch*\"");
    // Said no to, nothing opens.
    let windows = v("(length (window-list))");
    v("(float-buffer)");
    v("(%prompt-reply *prompt-next-id* nil)");
    assert_eq!(v("(length (window-list))"), windows);

    // --- the keys, and M-x --------------------------------------------------------
    // A config ends with this.
    v("(refresh-commands)");
    let ed = shared.lock().unwrap();
    let commands = &ed.commands;
    for name in ["float-buffer", "window-dock-top-left", "window-wider", "window-balance", "next-float"] {
        // Its docstring after it, which is what says what it does.
        let entry = commands.iter().find(|c| c.split_whitespace().next() == Some(name));
        assert!(entry.is_some_and(|e| e.len() > name.len() + 10), "M-x offers {name} as {entry:?}");
    }
    drop(ed);
    for (key, command) in [("h", "window-focus-left"), ("L", "window-dock-right"), ("=", "window-balance"), ("<tab>", "next-float"), ("b", "float-buffer")] {
        let bound = format!("(third (find \"SPC w {key}\" (key-bindings) :key #'second :test #'string=))");
        assert_eq!(v(&bound), format!("\"{command}\""));
    }

    let _ = std::fs::remove_dir_all(&dir);
}

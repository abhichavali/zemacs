//! Which primitives ask for a frame: every one that writes, and none that looks.
//!
//! The draw loop draws when `Editor::generation` has moved and comes round when
//! it is woken, and the Lisp thread raises no window event, so a primitive that
//! writes and says neither leaves a stale screen until something else happens.
//! The other mistake is cheaper and was made for a long time: every `(point)`
//! in a hook asked for a frame too, and most frames drawn while moving through
//! an org file were thrown away because nothing in them had changed.
//!
//! So both directions are pinned, over *every* `defprim` in `shim.c`: a new one
//! fails here until it is put in one of the lists below.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use zemacs_core::{EditorCommand, Shared};

/// How often the main loop would have been woken.
static WOKEN: AtomicUsize = AtomicUsize::new(0);

/// Primitives that change the editor, each in a call that is one.
const WRITES: &[(&str, &str)] = &[
    ("SET-BACKGROUND", "(set-background 0.1 0.1 0.1)"),
    ("SET-FOREGROUND", "(set-foreground 0.9 0.9 0.9)"),
    ("SET-SYNTAX-COLOR", "(set-syntax-color \"keyword\" 0.5 0.5 0.5)"),
    ("SET-FACE-STYLE", "(set-face-style \"keyword\" 1 0)"),
    ("RESET-FACES", "(reset-faces)"),
    ("SET-LINE-NUMBERS", "(set-line-numbers t)"),
    ("SET-TEXT-WIDTH", "(set-text-width 60)"),
    ("SET-LINE-OVERFLOW", "(set-line-overflow \"wrap\")"),
    ("SET-MAJOR-MODE", "(set-major-mode \"text-mode\")"),
    ("SET-NO-GUTTER-MODES", "(set-no-gutter-modes \"pdf-mode\")"),
    ("SET-MINOR-MODE", "(set-minor-mode \"some-minor\" t)"),
    ("MESSAGE", "(message \"hello\")"),
    ("DASHBOARD-BANNER", "(dashboard-banner \"hi\")"),
    ("DASHBOARD-LOGO", "(dashboard-logo 0)"),
    ("CLEAR-DASHBOARD-ITEMS", "(clear-dashboard-items)"),
    ("%DASHBOARD-ITEM", "(%dashboard-item \"k\" \"label\" \"(point)\" nil)"),
    ("DEFINE-KEY", "(define-key \"normal\" \"g z\" \"undo\")"),
    ("INSERT", "(insert \"abc \")"),
    ("CLEAR-COMMANDS", "(clear-commands)"),
    ("REGISTER-COMMAND", "(register-command \"some-command\")"),
    ("%DO", "(overlay-put (make-overlay 0 2) 'face 'keyword)"),
    ("GOTO-CHAR", "(goto-char 2)"),
    ("DELETE-REGION", "(delete-region 0 1)"),
    ("%UNDO-GROUP-BEGIN", "(%undo-group-begin)"),
    ("REPLACE-REGION", "(replace-region 0 1 \"zz\")"),
    // The version is wrong on purpose: refused, and still on the safe side.
    ("%REPLACE-BUFFER-RANGE", "(%replace-buffer-range 1 0 0 1 \"y\")"),
    ("%DRAW-PAGE", "(%draw-page 9999 '((1 \"a\")) nil)"),
    ("%DRESS-PAGE", "(%dress-page 9999 '((1 \"a\")))"),
    ("%MAKE-MARKER", "(%make-marker 1 0)"),
    ("SET-MARKER", "(set-marker 1 2)"),
    ("DELETE-MARKER", "(delete-marker 1)"),
    ("%MAKE-OVERLAY", "(make-overlay 0 2)"),
    ("%IMAGE-FILE", "(%image-file FIGURE 0)"),
    ("SET-EVIL-STATE", "(set-evil-state \"insert\")"),
    ("OPEN-PROMPT", "(open-prompt \"command\")"),
    // Last: it puts another buffer on screen.
    ("SHOW-DASHBOARD", "(show-dashboard)"),
];

/// ...and the ones only the application can carry out, which it does on the
/// loop's next turn: the loop has to be woken for it.
const SENT: &[(&str, &str)] = &[
    ("FIND-FILE", "(find-file \"/tmp/no-such-file\")"),
    ("%SAVE-FILE", "(%save-file nil)"),
];

/// Primitives that only look at the editor, or never see it.
const LOOKS: &[(&str, &str)] = &[
    ("%GIT", "(%git \"--version\")"),
    ("%QUERY", "(list (point) (line-number) (buffer-name) (minor-modes) (overlays-in 0 5) (fold-ranges))"),
    ("%QUERY-STRING", "(list (buffer-string) (line-string) (buffer-substring 0 2))"),
    ("%UNDO-GROUP-END", "(%undo-group-end)"),
    ("%JSON-QUOTE", "(%json-quote \"a\")"),
    ("STRING-WIDTH", "(string-width \"漢字\")"),
    ("HIGHLIGHT", "(highlight \"python\" \"x = 1\")"),
];

/// Not called here, and why.
const SKIPPED: &[(&str, &str)] = &[
    ("QUIT", "it is `MESSAGE`'s route, and ends the editor"),
    ("%LATEX-PREVIEW", "needs TeX; it stores its picture as `%IMAGE-FILE` does"),
    ("%RPC-START", "a child process: its answers wake the loop themselves"),
    ("%RPC-SEND", "as above"),
    ("%RPC-RESPOND", "as above"),
    ("%RPC-STOP", "as above"),
    ("%REMOTE-PROBE", "ssh, and it never sees the editor"),
];

fn settle(lisp: &zemacs_lisp::Lisp) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !lisp.settled() {
        assert!(Instant::now() < deadline, "the image never went idle");
        std::thread::sleep(Duration::from_millis(1));
    }
    // `settled` counts the form done a moment before `lisp_idle` wakes the loop.
    std::thread::sleep(Duration::from_millis(5));
}

/// How far the generation and the wake count moved while `form` ran. An error in
/// the form is a `message`, which would pass for a write, so it fails the test.
fn cost(shared: &Shared, lisp: &zemacs_lisp::Lisp, form: &str) -> (u64, usize) {
    settle(lisp);
    let said = shared.lock().unwrap().messages.len();
    let (gen, woken) = (shared.lock().unwrap().generation, WOKEN.load(Ordering::SeqCst));
    // NIL at the end, so that the value is not echoed: an echo is a write.
    lisp.eval(format!("(progn {form} nil)"));
    settle(lisp);
    let ed = shared.lock().unwrap();
    if let Some(e) = ed.messages[said.min(ed.messages.len())..].iter().find(|m| m.contains("error")) {
        panic!("{form}: {e}");
    }
    (ed.generation - gen, WOKEN.load(Ordering::SeqCst) - woken)
}

#[test]
fn a_write_of_every_kind_asks_for_a_frame_and_a_question_does_not() {
    let dir = std::env::temp_dir().join(format!("zemacs_frames-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let figure = dir.join("dot.svg");
    std::fs::write(
        &figure,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4"/></svg>"#,
    )
    .unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(&init, "(in-package :zemacs)\n").unwrap();

    zemacs_core::set_waker(|| {
        WOKEN.fetch_add(1, Ordering::SeqCst);
    });
    let (tx, rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    shared.lock().unwrap().load("one two three\nfour (five)\n", Some("/tmp/frames.py".into()), Some("python".into()));
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);

    // Every primitive is in exactly one of the lists.
    let shim = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/shim.c")).unwrap();
    let mut known: Vec<&str> = [WRITES, SENT, LOOKS, SKIPPED].iter().flat_map(|l| l.iter()).map(|p| p.0).collect();
    known.sort();
    let mut there: Vec<&str> = shim
        .split("\n  defprim(\"")
        .skip(1)
        .filter_map(|l| l.split('"').next())
        .collect();
    there.sort();
    assert_eq!(known, there, "a primitive that no list here says how to treat");

    for (name, form) in LOOKS {
        assert_eq!(cost(&shared, &lisp, form), (0, 0), "{name} only looks, and asked for a frame: {form}");
    }
    // A hook's worth of them in a row is still nothing.
    assert_eq!(cost(&shared, &lisp, "(dotimes (i 100) (point) (matching-bracket (point)))"), (0, 0));

    for (name, form) in WRITES {
        let form = form.replace("FIGURE", &format!("{:?}", figure.display().to_string()));
        let (moved, woken) = cost(&shared, &lisp, &form);
        assert!(moved > 0, "{name} wrote and the frame would not have been drawn: {form}");
        assert!(woken > 0, "{name} wrote and the parked loop was not woken: {form}");
    }
    for (name, form) in SENT {
        while rx.try_recv().is_ok() {}
        let (_, woken) = cost(&shared, &lisp, form);
        assert!(woken > 0, "{name} is waiting for a loop nobody woke: {form}");
        let sent: Vec<EditorCommand> = rx.try_iter().collect();
        assert!(sent.iter().any(EditorCommand::needs_app), "{name} reached the app: {sent:?}");
    }

    // The frame waits for the rest of the form whatever its first write was. A
    // new overlay is one whose face the next line sets, and the primitives that
    // answer with a handle used to start no hold: that frame showed neither.
    settle(&lisp);
    let cap = Duration::from_secs(30);
    assert!(!zemacs_core::frame_held(cap), "nothing is being written");
    lisp.eval("(progn (make-overlay 0 2) (sleep 0.3) nil)".into());
    let deadline = Instant::now() + Duration::from_secs(20);
    while !zemacs_core::frame_held(cap) {
        assert!(!lisp.settled() && Instant::now() < deadline, "`make-overlay` held no frame");
        std::thread::sleep(Duration::from_millis(1));
    }
    settle(&lisp);
    assert!(!zemacs_core::frame_held(cap), "the form is done, so the frame is drawn");
    // ...and a form that only looks holds nothing back.
    lisp.eval("(progn (point) (sleep 0.1) nil)".into());
    while !lisp.settled() {
        assert!(!zemacs_core::frame_held(cap), "a question held a frame");
        std::thread::sleep(Duration::from_millis(1));
    }

    let _ = std::fs::remove_dir_all(&dir);
}

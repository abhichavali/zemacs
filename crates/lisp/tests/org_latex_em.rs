//! A preview follows the text's size without the cursor visiting it.
//!
//! A preview is a bitmap rasterised at the em the renderer had parked
//! (`Editor::font_px`) and drawn at its own size for good, so one made before
//! the first frame or before a zoom stayed the old size until point walked into
//! it. What is pinned: when the em changes and `em-changed-hook` runs, the
//! equation is typeset again at the new size *in place* — the same overlay,
//! never taken down, holding a larger image — with point nowhere near it.
//!
//! Needs `latex` and `dvipng` on PATH, and passes vacuously without them.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Mode, Shared};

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

fn on_path(program: &str) -> bool {
    std::process::Command::new("sh")
        .args(["-c", &format!("command -v {program}")])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The one preview's overlay id and its image's height, once there is one.
fn preview(ed: &Editor) -> Option<(usize, u32)> {
    let o = ed.buffer.overlays().iter().find(|o| o.image.is_some())?;
    Some((o.id as usize, ed.image(o.image?)?.height))
}

#[test]
fn a_preview_is_typeset_again_at_the_new_size_when_the_text_changes_size() {
    if !(on_path("latex") && on_path("dvipng")) {
        eprintln!("skipped: no latex/dvipng");
        return;
    }
    let init = std::env::temp_dir()
        .join(format!("zemacs_test_org_latex_em_init-{}.lisp", std::process::id()));
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n(load {:?} :verbose nil :print nil)\n\
             (load {:?} :verbose nil :print nil)\n(message \"em test init loaded\")\n",
            runtime("modes/modes.lisp"),
            runtime("modes/org-latex.lisp"),
        ),
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    wait(&shared, "the init file", |ed| {
        ed.messages.iter().any(|m| m == "em test init loaded").then_some(())
    });

    {
        let mut ed = shared.lock().unwrap();
        ed.font_px = 16.0;
        ed.load("", Some(PathBuf::from("/tmp/zemacs_org_latex_em_test.org")), None);
        ed.apply(EditorCommand::SetMode(Mode::Insert));
        ed.apply(EditorCommand::InsertText("before $x^2$ after\n".into()));
        ed.apply(EditorCommand::SetMode(Mode::Normal));
    }
    lisp.eval("(org-mode)".into());
    wait(&shared, "org-mode", |ed| (ed.buffer.major_mode == "org-mode").then_some(()));
    // Point at the start of the buffer, outside the equation, and left there.
    lisp.eval("(progn (goto-char 0) (org-latex-preview-new))".into());
    let (id, small) = wait(&shared, "the first preview", preview);

    // What the renderer does when the font, a zoom or the display changes.
    shared.lock().unwrap().font_px = 32.0;
    lisp.eval("(em-changed-hook)".into());
    let (same, large) = wait(&shared, "a larger preview", |ed| {
        preview(ed).filter(|&(_, h)| h > small)
    });
    assert_eq!(same, id, "re-typeset in place, not taken down and made again");
    assert!(large >= small * 3 / 2, "twice the em is not a few pixels taller: {small} -> {large}");
    assert_eq!(shared.lock().unwrap().buffer.cursor, 0, "point never went near it");
}

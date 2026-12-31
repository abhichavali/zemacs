//! What a file's name says about it, in the pickers as in dired: the icon and colour
//! that `add-dired-type` gives an ending reach `Editor::file_kinds`, which the file
//! and buffer pickers are drawn from without asking the image.
//!
//! The chain is `runtime/modes/dired.lisp`, the `file-kind` verb in `command_for`,
//! which finds the icon's file, and its arm in `Editor::apply`.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, HlKind, Shared};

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

/// The name of the shape a file is marked with, and its colour.
fn kind(ed: &Editor, name: &str) -> Option<(String, HlKind)> {
    let kind = ed.file_kinds.of(name)?;
    Some((Path::new(&*kind.icon).file_stem()?.to_str()?.to_string(), kind.face))
}

#[test]
fn the_pickers_know_a_file_by_what_dired_was_told() {
    let entry = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/init.lisp"))
        .expect("runtime/init.lisp must exist");
    // Where the shipped icons are looked for, which the app says and this has to.
    std::env::set_var("ZEMACS_RUNTIME", entry.parent().unwrap());
    let init = std::env::temp_dir().join(format!("zemacs_file_kind-{}.lisp", std::process::id()));
    std::fs::write(
        &init,
        format!(
            r#"(in-package :zemacs)
(load {:?} :verbose nil :print nil)
(add-dired-type '(".zig" "Build.Zig") :icon "gear" :face "warning" :kind "Code")
(add-dired-type ".odd" :icon "no-such-shape" :face "warning")
(message "KINDS")
"#,
            entry.display().to_string()
        ),
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let _lisp = zemacs_lisp::spawn(tx, shared.clone(), init.clone());
    wait(&shared, "the config", |ed| ed.messages.iter().any(|m| m == "KINDS").then_some(()));

    let ed = shared.lock().unwrap();
    // The shipped table, by an ending, a whole name, and the two that are neither.
    let icon = |name: &str| kind(&ed, name).map(|(icon, _)| icon);
    assert_eq!(icon("crates/core/src/lib.rs"), icon("main.rs"));
    assert_ne!(icon("main.rs"), icon("whatever.unheard-of"));
    assert_eq!(icon("docs/").as_deref(), Some("folder"));
    assert_eq!(icon("whatever.unheard-of").as_deref(), Some("file"));
    // A config's own, whatever the case it is written in.
    assert_eq!(kind(&ed, "src/a.zig"), Some(("gear".into(), HlKind::Warning)));
    assert_eq!(kind(&ed, "build.zig"), Some(("gear".into(), HlKind::Warning)));
    // A shape that is not there is no reason to lose the row its mark.
    assert_eq!(icon("a.odd").as_deref(), Some("file"));
    let _ = std::fs::remove_file(&init);
}

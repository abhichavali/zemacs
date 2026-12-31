//! A theme may say how the editor looks and not only what colour it is, and three
//! things hold whatever it says: what a config set stays set, what one theme asked
//! for is gone when the next is loaded, and a mode's claim is over both.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::sync::Arc;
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

/// Mode hooks are queued by core and run by the application; headless, this
/// thread stands in for it. Same dispatch as `crates/app/src/readers.rs`.
fn pump(shared: Shared, lisp: Arc<zemacs_lisp::Lisp>) {
    std::thread::spawn(move || loop {
        let hooks = std::mem::take(&mut shared.lock().unwrap().pending_hooks);
        for hook in hooks {
            lisp.eval(format!(
                "(let ((h (find-symbol {:?} :zemacs))) (when (and h (fboundp h)) (funcall h)))",
                hook.to_uppercase()
            ));
        }
        std::thread::sleep(Duration::from_millis(2));
    });
}

fn runtime(file: &str) -> String {
    std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").join(file))
        .unwrap_or_else(|e| panic!("runtime/{file} must exist: {e}"))
        .display()
        .to_string()
}

#[test]
fn a_theme_changes_the_look_and_never_what_the_config_set() {
    let dir = std::env::temp_dir().join(format!("zemacs_theme_look-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n(setf *runtime-dir* {:?})\n(load {:?} :verbose nil :print nil)\n\
             (set-shadow-strength 10)\n\
             (load {:?} :verbose nil :print nil)\n\
             (set-corner-radius 3)\n\
             (defun wear (&rest look) (setf *theme-look* nil) (apply #'theme-look look) (%apply-theme-look))\n\
             (message \"theme look test init loaded\")\n",
            format!("{}/", runtime("")),
            runtime("library.lisp"),
            runtime("modes/modes.lisp"),
        ),
    )
    .unwrap();
    let (tx, rx) = crossbeam_channel::unbounded::<EditorCommand>();
    let shared: Shared = Default::default();
    let lisp = Arc::new(zemacs_lisp::spawn(tx, shared.clone(), init));
    pump(shared.clone(), lisp.clone());
    std::thread::spawn(move || while rx.recv().is_ok() {});
    wait(&shared, "the init file", |ed| {
        ed.messages.iter().any(|m| m == "theme look test init loaded").then_some(())
    });

    lisp.eval("(wear :corner-radius 20 :shadow-strength 90 :pane-gap 12 :tab-style \"pill\" :font-scale 130 :ui-font \"Inter\")".into());
    wait(&shared, "the theme's gap", |ed| (ed.settings.look.pane_gap == 12).then_some(()));
    {
        let ed = shared.lock().unwrap();
        let look = ed.settings.look;
        assert_eq!(look.tab_style.name(), "pill");
        assert_eq!(look.radius, 3, "the config set it after the modes loaded");
        assert_eq!(look.shadow, 10, "and this one before");
        assert_eq!(look.font_scale, 100, "a scale is for the font it came with, and there was none");
        assert!(ed.settings.ui_path.as_deref().is_some_and(|p| p.ends_with("Inter-Regular.ttf")));
    }

    // A mode's claim is over the theme's word, and gives it back.
    lisp.eval("(set-mode-local 'fundamental-mode 'pane-gap 1)".into());
    lisp.eval("(progn (setf *major-mode* \"fundamental-mode\") (%refresh-settings))".into());
    wait(&shared, "the mode's gap", |ed| (ed.settings.look.pane_gap == 1).then_some(()));
    lisp.eval("(progn (setf *major-mode* nil) (%refresh-settings))".into());
    wait(&shared, "the theme's gap again", |ed| (ed.settings.look.pane_gap == 12).then_some(()));

    // The next theme names its own font and nothing else.
    lisp.eval("(wear :font '(\"No Such Font\" \"JetBrains Mono\") :font-scale 130)".into());
    wait(&shared, "the next theme's scale", |ed| (ed.settings.look.font_scale == 130).then_some(()));
    {
        let ed = shared.lock().unwrap();
        assert_eq!(ed.settings.look.pane_gap, 0, "nothing of the last theme is left");
        assert_eq!(ed.settings.look.tab_style.name(), "flat");
        assert_eq!(ed.settings.ui_path, None);
        assert!(ed.settings.font_path.as_deref().is_some_and(|p| p.ends_with("JetBrainsMono-Regular.ttf")));
    }

    // Colours only, for whoever wants that.
    lisp.eval("(progn (setf *theme-looks* nil) (wear :pane-gap 12 :font \"JetBrains Mono\"))".into());
    wait(&shared, "no font of the theme's", |ed| ed.settings.font_path.is_none().then_some(()));
    assert_eq!(shared.lock().unwrap().settings.look.pane_gap, 0);

    let _ = std::fs::remove_dir_all(&dir);
}

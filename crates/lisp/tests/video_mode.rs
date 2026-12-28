//! A film opens in `video-mode`, and its keys say what the film should do.
//!
//! What is pinned is the Lisp half and core's: the mode is reached from the
//! file name alone, each command changes the film on the buffer and nothing
//! else, `video-state` reads it back in the same form that wrote it, and the
//! film goes when the mode or the buffer does. No player runs here, since that
//! is the application's; `crates/video/tests/playback.rs` is about it.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, ReadOnly, Shared, Video};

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
            panic!("timed out waiting for {what}; film={:?} last={seen:#?}", ed.buffer.video);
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

/// What `open_file` does for a film.
fn open(shared: &Shared, name: &str) {
    let mut ed = shared.lock().unwrap();
    ed.load(name, Some(Path::new("/tmp").join(name)), None);
    ed.apply(EditorCommand::SetReadOnly(true));
}

#[test]
fn a_film_opens_playing_and_its_keys_say_what_it_should_do() {
    let dir = std::env::temp_dir().join(format!("zemacs_video_mode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let init = dir.join("init.lisp");
    let load = |file| format!("(load {:?} :verbose nil :print nil)\n", runtime(file));
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n{}{}{}(message \"video mode test init loaded\")\n",
            load("library.lisp"),
            load("modes/modes.lisp"),
            load("modes/video.lisp"),
        ),
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = Arc::new(zemacs_lisp::spawn(tx, shared.clone(), init));
    pump(shared.clone(), lisp.clone());
    wait(&shared, "the init file", |ed| {
        ed.messages.iter().any(|m| m == "video mode test init loaded").then_some(())
    });
    let film = |what: &str, f: &dyn Fn(&Video) -> bool| {
        wait(&shared, what, |ed| ed.buffer.video.as_ref().filter(|v| f(v)).map(|_| ()))
    };

    // Upper-case, since extensions are not case-sensitive to anyone.
    for name in ["a.MP4", "b.mov", "c.m4v"] {
        open(&shared, name);
        film(name, &|v| v.playing && v.path == Path::new("/tmp").join(name));
        assert_eq!(shared.lock().unwrap().buffer.major_mode, "video-mode");
    }
    // What the player will say of it.
    shared.lock().unwrap().buffer.video.as_mut().unwrap().duration = 600_000;

    lisp.eval("(video-toggle-play)".into());
    film("a pause", &|v| !v.playing);
    // Three in one form: the second starts from where the first is going.
    lisp.eval("(progn (video-forward-long) (video-forward) (video-back))".into());
    film("a minute on", &|v| v.seek == Some(60_000));
    lisp.eval("(video-back-long)".into());
    film("and back", &|v| v.seek == Some(0));
    lisp.eval("(progn (video-faster) (video-faster) (video-slower))".into());
    film("a quarter faster", &|v| v.speed == 125);
    lisp.eval("(video-normal-speed)".into());
    film("its own speed", &|v| v.speed == 100);

    // The bar and the picture, as the application reports a click on them.
    lisp.eval("(%video-click 42000 0)".into());
    film("a place on the bar", &|v| v.position == 42_000 && !v.playing);
    lisp.eval("(message (format nil \"STATE ~s\" (video-state)))".into());
    let state = wait(&shared, "what video-state says", |ed| {
        ed.messages.iter().find(|m| m.starts_with("STATE ")).cloned()
    });
    assert_eq!(
        state.split_whitespace().collect::<Vec<_>>().join(" "), // the printer breaks long lines
        "STATE (:PLAYING NIL :POSITION 42000 :DURATION 600000 :SIZE (0 0) :SPEED 100 :ENDED NIL)"
    );
    lisp.eval("(%video-click t 0)".into());
    film("a click on the picture", &|v| v.playing);

    // Sound is the editor's, not the film's: another one is as loud.
    lisp.eval("(progn (video-volume-down) (video-volume-down) (video-volume-up) (video-toggle-mute))".into());
    wait(&shared, "the sound", |ed| {
        (ed.settings.video_volume == 90 && ed.settings.video_muted).then_some(())
    });

    // The file read again is another film, from its beginning.
    let first = shared.lock().unwrap().buffer.video.as_ref().unwrap().id;
    lisp.eval("(video-reload)".into());
    film("it read again", &|v| v.id != first && v.position == 0 && v.playing);

    // Out of the mode, out of the film: the name is text again. (Not by way of
    // `fundamental-mode', which goes by the extension and comes straight back.)
    // And into it again, not playing when the config says so.
    assert_eq!(shared.lock().unwrap().buffer.read_only(), ReadOnly::Claimed);
    lisp.eval("(progn (setf *video-autoplay* nil) (set-major-mode \"text-mode\"))".into());
    wait(&shared, "the film gone", |ed| ed.buffer.video.is_none().then_some(()));
    lisp.eval("(set-major-mode \"video-mode\")".into());
    film("it back, waiting", &|v| !v.playing);

    lisp.eval("(video-quit)".into());
    wait(&shared, "the buffer gone", |ed| {
        ed.buffers().all(|b| b.name() != "c.m4v").then_some(())
    });
    let _ = std::fs::remove_dir_all(dir);
}

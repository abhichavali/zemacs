//! A film among the text: found, drawn in place of the lines that ask for it, and
//! put aside for them while point is there.
//!
//! What is pinned is where one comes from and whose path it is, that nothing
//! plays until it is asked to, that the lines can be typed in and the film
//! follows them, and which film a command means when there are several. Reading
//! the tags is `crates/core/src/video_tags.rs`, with tests of its own, and no
//! player runs here: `crates/video/tests/playback.rs` is about that.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Film, Shared};

const PATIENCE: Duration = Duration::from_secs(20);

const PAGE: &str = r#"Above.

#+begin_export html
<video controls width="720" src="../videos/first.mp4"></video>
#+end_export

[[file:second.mp4]]
<video src="bare.mp4"></video>

#+begin_export html
<video src="https://example.org/third.mp4"></video>
#+end_export
Below.
"#;

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            let ed = shared.lock().unwrap();
            let seen = &ed.messages[ed.messages.len().saturating_sub(8)..];
            panic!("timed out waiting for {what}; films={:#?} last={seen:#?}", films(&ed));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Hooks are queued by core and run by the application; headless, this thread
/// stands in for it. Same dispatch as `crates/app/src/readers.rs`.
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

/// Each film among the live buffer's text, with the lines it is over.
fn films(ed: &Editor) -> Vec<(usize, usize, Film)> {
    let line = |at: usize| ed.buffer.text.char_to_line(at) + 1;
    let on = ed.buffer.overlays().iter().filter_map(|o| Some((line(o.start), line(o.end), (**o.film.as_ref()?).clone())));
    on.collect()
}

#[test]
fn a_film_a_document_asks_for_is_drawn_in_it_and_its_lines_can_still_be_edited() {
    let init = std::env::temp_dir().join(format!("zemacs_video_inline-{}.lisp", std::process::id()));
    let modules = [
        "library.lisp",
        "modes/modes.lisp",
        "plugins/project.lisp",
        "modes/video.lisp",
        "modes/org-latex.lisp",
        "modes/org-modern.lisp",
        "modes/video-inline.lisp",
    ];
    let loads: String =
        modules.iter().map(|m| format!("(load {:?} :verbose nil :print nil)\n", runtime(m))).collect();
    std::fs::write(&init, format!("(in-package :zemacs)\n{loads}(message \"video inline init loaded\")\n")).unwrap();
    let (tx, rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = Arc::new(zemacs_lisp::spawn(tx, shared.clone(), init.clone()));
    pump(shared.clone(), lisp.clone());
    wait(&shared, "the init file", |ed| ed.messages.iter().any(|m| m == "video inline init loaded").then_some(()));
    let when = |what: &str, f: &dyn Fn(&[(usize, usize, Film)]) -> bool| {
        wait(&shared, what, |ed| Some(films(ed)).filter(|v| f(v)))
    };
    // The two hooks the application calls, as it does after a key.
    let go = |line: usize| {
        lisp.eval(format!("(progn (goto-char (point-min)) (dotimes (i {}) (goto-char (1+ (line-end)))) (point-moved-hook))", line - 1));
    };
    let edit = |from: usize, to: usize, text: &str| {
        lisp.eval(format!("(progn (goto-char {from}) (replace-region {from} {to} {text:?}) (after-change-hook))"));
    };

    // --- found, and standing still ------------------------------------------
    //
    // The block and the link, and not the bare tag, which org does not export, nor
    // the film on another machine. Paths are the document's, not the process's.
    shared.lock().unwrap().load(PAGE, Some("/tmp/notes/page.org".into()), None);
    lisp.eval("(org-mode)".into());
    let found = when("the films", &|v| v.len() == 2);
    let at: Vec<_> = found.iter().map(|(a, b, f)| (*a, *b, f.video.path.to_str().unwrap(), f.width)).collect();
    assert_eq!(at, [(3, 5, "/tmp/notes/../videos/first.mp4", 720), (7, 7, "/tmp/notes/second.mp4", 0)]);
    assert!(found.iter().all(|(.., f)| !f.video.playing && !f.under));
    let hidden = |ed: &Editor| (0..12).filter(|l| ed.buffer.fold_over(*l).is_some()).map(|l| l + 1).collect::<Vec<_>>();
    assert_eq!(hidden(&shared.lock().unwrap()), [4, 5]);
    let first = found[0].2.video.id;

    // --- point goes in, and the lines are back over it -----------------------
    go(3);
    when("its lines", &|v| v[0].2.under && !v[1].2.under);
    assert!(hidden(&shared.lock().unwrap()).is_empty());
    // The key that follows a link plays it here.
    lisp.eval("(org-open-at-point)".into());
    when("it playing", &|v| v[0].2.video.playing && !v[1].2.video.playing);
    go(1);
    when("them put away, and it still playing", &|v| !v[0].2.under && v[0].2.video.playing);

    // --- which one is meant --------------------------------------------------
    //
    // Point is at neither: the last one used, until a click makes that another.
    lisp.eval("(video-toggle-play)".into());
    when("the first stopped", &|v| !v[0].2.video.playing);
    lisp.eval("(%video-click t (first (second (%video-overlays (point-min) (point-max)))))".into());
    lisp.eval("(video-faster)".into());
    when("the second playing, and faster", &|v| v[1].2.video.playing && v[1].2.video.speed == 125 && v[0].2.video.speed == 100);

    // --- editing it ------------------------------------------------------------
    //
    // Nothing is looked for again until the line is left, so a path half typed is
    // not asked for; then it is another film, and the other one goes on.
    go(4);
    when("its lines again", &|v| v[0].2.under);
    let from = PAGE.find("720").unwrap();
    edit(from, from + 3, "50%");
    wait(&shared, "the edit", |ed| ed.buffer.text.to_string().contains("50%").then_some(()));
    assert_eq!(films(&shared.lock().unwrap())[0].2.width, 720);
    go(1);
    let v = when("the new width", &|v| v.len() == 2 && v.iter().any(|(.., f)| f.width == -50));
    let changed = v.iter().find(|(a, ..)| *a == 3).unwrap();
    assert!(changed.2.video.id != first && !changed.2.under);
    assert!(v.iter().find(|(a, ..)| *a == 7).unwrap().2.video.playing, "the other was left alone");
    // Its block gone, so is it.
    edit(0, PAGE.find("[[").unwrap(), "");
    lisp.eval("(video-inline-new)".into());
    when("one film", &|v| v.len() == 1);

    // --- one that cannot be played ---------------------------------------------
    //
    // As the application reports it: the text is back, and nobody asks again.
    lisp.eval("(message (format nil \"~d overlays\" (length (%video-overlays 0 (point-max)))))".into());
    wait(&shared, "its overlay", |ed| ed.messages.iter().any(|m| m == "1 overlays").then_some(()));
    let id = films(&shared.lock().unwrap())[0].2.video.id;
    shared.lock().unwrap().drop_video(id);
    lisp.eval("(progn (video-inline-new) (message \"looked\"))".into());
    wait(&shared, "a look", |ed| ed.messages.iter().any(|m| m == "looked").then_some(()));
    assert!(films(&shared.lock().unwrap()).is_empty());
    lisp.eval("(video-inline-refresh)".into());
    when("it asked for by hand", &|v| v.len() == 1);

    // --- the whole window --------------------------------------------------------
    //
    // It opens as its file does, goes on from where it was, and leaves the one in
    // the document where it stopped.
    lisp.eval(
        "(let ((on (first (first (%video-overlays 0 (point-max))))))
           (%video-click 1500 on) (%video-click t on) (video-faster) (video-full-frame))".into(),
    );
    let path = wait(&shared, "the file asked for", |_| {
        rx.try_iter().find_map(|c| match c {
            EditorCommand::OpenFile(path) => Some(path),
            _ => None,
        })
    });
    assert_eq!(path, Path::new("/tmp/notes/second.mp4"));
    when("the one in the text stopped", &|v| !v[0].2.video.playing);
    {
        let mut ed = shared.lock().unwrap();
        ed.load("second.mp4", Some(path), None);
        ed.apply(EditorCommand::SetReadOnly(true));
    }
    wait(&shared, "it going on in the window", |ed| {
        let v = ed.buffer.video.as_ref()?;
        (v.playing && v.seek == Some(1500) && v.speed == 125).then_some(())
    });
    lisp.eval("(progn (%video-click 2500 0) (video-quit))".into());
    wait(&shared, "the document again", |ed| ed.buffer.video.is_none().then_some(()));
    when("where the window left it", &|v| v.len() == 1 && v[0].2.video.position == 2500 && !v[0].2.video.playing);

    // --- a notebook ----------------------------------------------------------------
    //
    // Prose in some other mode, as `*org-hosts*' names it: there the bare tag is a
    // film too, and one outside the prose, in a code cell, is a string in a program.
    lisp.eval("(push (cons 'text-mode (lambda () (list (cons 0 32)))) *org-hosts*)".into());
    {
        let mut ed = shared.lock().unwrap();
        ed.load("<video src='cell.mp4'></video>\n\n<video src='code.mp4'></video>\n", Some("/tmp/notes/n.txt".into()), None);
        ed.apply(EditorCommand::SetMajorMode("text-mode".into()));
    }
    lisp.eval("(video-inline-new)".into());
    let v = when("the cell's film", &|v| !v.is_empty());
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].2.video.path, Path::new("/tmp/notes/cell.mp4"));
    let _ = std::fs::remove_file(init);
}

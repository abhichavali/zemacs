//! Every shipped theme says something about itself and has a picture.
//!
//! `themes.rs` reads the theme files as text, which is right for faces and
//! useless here: a picture is what its form *draws*. So this loads each theme
//! through `load-theme`, in a real image, and checks what the editor was handed:
//! a tagline of its own, and frames that are all the size asked for, plain ASCII
//! and actually moving, and not one of them drawn before it was asked for. It also pins the two things
//! the prompt relies on: a whole row of the theme list is a valid argument, and
//! a theme without a picture takes the last theme's away.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, Shared};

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

fn runtime(file: &str) -> String {
    std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").join(file))
        .unwrap_or_else(|e| panic!("runtime/{file} must exist: {e}"))
        .display()
        .to_string()
}

#[test]
fn every_theme_has_a_tagline_and_a_picture_that_moves() {
    let dir = std::env::temp_dir().join(format!("zemacs_theme_character-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n(defparameter *runtime-dir* #p\"{}/\")\n\
             (load {:?} :verbose nil :print nil)\n(message \"theme test init loaded\")\n",
            runtime(""),
            runtime("library.lisp"),
        ),
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    wait(&shared, "the init file", |ed| {
        ed.messages.iter().any(|m| m == "theme test init loaded").then_some(())
    });
    let after = |tag: &str, form: String| {
        lisp.eval(format!("(progn {form} (message \"done {tag}\"))"));
        wait(&shared, tag, |ed| {
            ed.messages.iter().any(|m| *m == format!("done {tag}")).then(|| ed.dashboard.clone())
        })
    };

    let mut names: Vec<String> = std::fs::read_dir(runtime("themes"))
        .unwrap()
        .map(|e| e.unwrap().path().file_stem().unwrap().to_string_lossy().to_string())
        .collect();
    names.sort();
    assert!(names.len() >= 32, "{names:?}");

    // The application asks for a picture a slice at a time and once somebody can
    // see it; this asks until it has the whole of it. `stage` is the dashboard's
    // size and the menu's box, for the ones that take the whole of it.
    let draw = |tag: &str, stage: &str| {
        after(
            tag,
            format!(
                "(loop while (and *theme-art* (or (null *art-reel*) (< (fifth *art-reel*) (second *art-reel*))
                                                  (not (equal (first *art-reel*) (list {stage})))))
                       do (%draw-theme-art {stage}))"
            ),
        )
    };

    let mut said = std::collections::HashMap::new();
    let mut wrong = Vec::new();
    let mut full = 0;
    for name in &names {
        let d = after(name, format!("(load-theme {name:?})"));
        let mut check = |ok: bool, what: String| {
            if !ok {
                wrong.push(format!("{name}: {what}"));
            }
        };
        let long = d.tagline.chars().count();
        check((1..=60).contains(&long), format!("tagline of {long} characters: {:?}", d.tagline));
        if let Some(other) = said.insert(d.tagline.clone(), name.clone()) {
            check(false, format!("same tagline as {other}"));
        }
        let Some(art) = &d.art else {
            check(false, "no picture".into());
            continue;
        };
        check(art.frames.is_empty(), "drawn before anybody could see it".into());
        check((60..=400).contains(&art.ms), format!("{} ms a frame", art.ms));
        full += usize::from(art.full);
        let stages: &[(usize, usize, &str)] = match art.full {
            true => &[(110, 29, "'(32 14 46 14)"), (200, 58, "'(77 23 46 21)"), (60, 20, "'(7 5 46 14)")],
            false => &[(56, 8, "nil")],
        };
        for &(cols, rows, menu) in stages {
            let d = draw(&format!("{name} {cols}"), &format!("{cols} {rows} {menu}"));
            let Some(art) = &d.art else {
                check(false, format!("errored at {cols}x{rows}"));
                break;
            };
            check(art.complete(), format!("only {} of {} frames at {cols}x{rows}", art.frames.len(), art.count));
            check((8..=160).contains(&art.count), format!("{} frames", art.count));
            check(art.size == (cols, rows), format!("{:?}, not {cols}x{rows}", art.size));
            let different: std::collections::HashSet<_> = art.frames.iter().collect();
            check(different.len() >= 4, format!("only {} different frames", different.len()));
        }
    }
    let errors: Vec<String> = shared
        .lock()
        .unwrap()
        .messages
        .iter()
        .filter(|m| m.starts_with("theme-art:") || m.starts_with("lisp error"))
        .cloned()
        .collect();
    assert!(wrong.is_empty() && errors.is_empty(), "\n  {}\n{errors:#?}", wrong.join("\n  "));
    assert!(full > 0, "no theme takes the whole dashboard, so none of that was tried");

    // What the prompt answers with is a row of the list, tagline and all.
    let d = after(
        "row",
        "(load-theme (find-if (lambda (r) (eql 0 (search \"nord \" r))) (theme-choices)))".into(),
    );
    assert!(d.art.is_some() && !d.tagline.is_empty());
    let current = after("current", "(message (format nil \"now ~s\" *current-theme*))".into());
    assert_eq!(current.tagline, d.tagline);
    assert!(shared.lock().unwrap().messages.iter().any(|m| m == "now \"nord\""));

    // A question about the last theme's small picture that `load-theme' overtook:
    // the full-screen one that took its place would error without its menu, and
    // must not be asked to draw without it.
    let d = after(
        "overtaken",
        "(progn (theme-art (:full t) (art-frames (first *art-menu*) (lambda (c f) (art-put c f 0 #\\x))))
                (%show-theme-character \"overtaken\") (%draw-theme-art) (%draw-theme-art 60 20 '(9 5 46 14)))".into(),
    );
    assert_eq!(d.art.map(|a| (a.count, a.size)), Some((9, (60, 20))));

    // No picture and a broken one both leave the tagline and take the old one away.
    let d = after("none", "(progn (setf *theme-art* nil) (%show-theme-character \"plain\") (%draw-theme-art))".into());
    assert_eq!((d.tagline.as_str(), d.art.is_none()), ("plain", true));
    let d = after(
        "broken",
        "(progn (theme-art () (error \"smudged\")) (%show-theme-character \"broken\")\
         (%draw-theme-art) (%draw-theme-art))".into(),
    );
    assert_eq!((d.tagline.as_str(), d.art.is_none()), ("broken", true));
    assert!(shared.lock().unwrap().messages.iter().any(|m| m.contains("smudged")));
}

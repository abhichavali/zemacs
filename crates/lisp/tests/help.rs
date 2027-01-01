//! `M-x help` (`SPC h h`): the user guide, then the Lisp reference, a heading at
//! a time.
//!
//! `%reference-sections` reads `docs/guide.org` and then `docs/reference.org` and the
//! other files of help, so what is pinned is the join between them. The guide comes
//! first. No file's preamble leaks into a section; the guide's title would otherwise end
//! the reference's last section. No heading appears twice, because `help` takes the first
//! match and a duplicate would hide the reference's section for good. The key is bound by
//! the library, so a config copied before the key existed still has it.
//!
//! Then the pages, by their keys: a topic and the ones beside it, the way back, a search in
//! the text of every topic that opens at what it found, all in one buffer. Every topic can
//! be drawn, and no link in one goes nowhere.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Key, Shared};

const PATIENCE: Duration = Duration::from_secs(20);

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            let ed = shared.lock().unwrap();
            let seen = &ed.messages[ed.messages.len().saturating_sub(10)..];
            panic!("timed out waiting for {what}; status={:?} last={seen:#?}", ed.status);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_message(shared: &Shared, what: &str, pred: impl Fn(&str) -> bool) {
    wait(shared, what, |ed| ed.messages.iter().any(|m| pred(m)).then_some(()));
}

/// Evaluate `form` and wait for its value to be `want`. Tagged, so an earlier
/// identical line cannot satisfy it.
fn says(shared: &Shared, lisp: &zemacs_lisp::Lisp, tag: &str, form: &str, want: &str) {
    lisp.eval(format!("(message (format nil \"{tag}=~a\" {form}))"));
    let want = format!("{tag}={want}");
    wait_message(shared, &format!("{form} => {want}"), |m| m == want);
}

/// What the app does with a key: apply what core can, and hand Lisp the rest.
fn press(shared: &Shared, lisp: &zemacs_lisp::Lisp, keys: impl IntoIterator<Item = Key>) {
    for key in keys {
        let mut ed = shared.lock().unwrap();
        for cmd in ed.handle_key(key) {
            match cmd {
                EditorCommand::CallLisp(form) => lisp.eval(form),
                cmd => ed.apply(cmd),
            }
        }
    }
}

/// Wait until the live buffer is the help on `topic`, drawn.
fn on(shared: &Shared, topic: &str) {
    let name = format!("*help: {topic}*");
    wait(shared, &name, |ed| (ed.buffer.name() == name && ed.buffer.scene.is_some()).then_some(()));
}

#[test]
fn help_shows_the_guide_first_and_every_heading_is_reachable() {
    let init = std::fs::canonicalize(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/init.lisp"),
    )
    .expect("runtime/init.lisp must exist");
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    wait_message(&shared, "init.lisp to finish loading", |m| m.contains("is driving the editor"));

    says(&shared, &lisp, "first", "(car (first (%reference-sections)))", "Start here");
    says(&shared, &lisp, "reference-too",
         "(and (assoc \"Notebooks\" (%reference-sections) :test #'string=) t)", "T");
    says(&shared, &lisp, "unique",
         "(let ((names (mapcar #'car (%reference-sections))))
            (= (length names) (length (remove-duplicates names :test #'string-equal))))",
         "T");
    says(&shared, &lisp, "no-preamble",
         "(notany (lambda (s) (or (search \"#+title: zemacs\" (cdr s))
                                 (search \"#+TITLE: Reference\" (cdr s))))
                  (%reference-sections))",
         "T");
    says(&shared, &lisp, "key",
         "(and (find \"SPC h h\" (where-is \"help\") :key #'second :test #'string=) t)", "T");

    // A word that is not a whole heading picks the first heading holding it.
    lisp.eval("(help \"org\")".into());
    on(&shared, "Org");
    says(&shared, &lisp, "text", "(subseq (buffer-string) 0 5)", "* Org");
    says(&shared, &lisp, "title", "(and (search \"Org\" (scene-words)) t)", "T");

    // The next topic, which is the next in the contents and not in the file, and back.
    press(&shared, &lisp, [Key::Char(']')]);
    on(&shared, "Videos");
    press(&shared, &lisp, [Key::Char('l')]);

    // What is typed straight after the `/` is typed in the page's own field, before Lisp
    // has heard of any of it, and is not lost when the page of what was found goes up. Nor
    // when it is typed before the topic gone back to is even there, as it is here.
    press(&shared, &lisp, "/whole hunk".chars().map(Key::Char));
    wait(&shared, "what was found", |ed| {
        let scene = ed.buffer.scene.as_ref()?;
        (scene.tally() == 1 && scene.field()?.text == "whole hunk").then_some(())
    });
    press(&shared, &lisp, [Key::Enter]);
    on(&shared, "Git with magit");
    wait(&shared, "the row it is in", |ed| {
        ed.buffer.scene.as_ref()?.go.iter().any(|(name, _)| &**name == "mark").then_some(())
    });
    assert!(!shared.lock().unwrap().typing_in_scene());

    // Words that are in no heading are looked for in the text, and `q` goes back.
    lisp.eval("(help \"whole hunk\")".into());
    wait(&shared, "the search", |ed| (ed.buffer.scene.as_ref()?.field()?.text == "whole hunk").then_some(()));
    press(&shared, &lisp, [Key::Esc, Key::Char('q')]);
    on(&shared, "Git with magit");
    wait(&shared, "the topic's page", |ed| ed.buffer.scene.as_ref()?.field()?.text.is_empty().then_some(()));

    // All of it in one buffer, whose text is there to be copied.
    says(&shared, &lisp, "one-buffer", "(count-if #'%help-buffer-p (buffer-list))", "1");
    press(&shared, &lisp, " mz".chars().map(Key::Char));
    wait(&shared, "the text", |ed| (ed.buffer.scene.is_none() && ed.buffer.major_mode == "help-text-mode").then_some(()));
    press(&shared, &lisp, " mz".chars().map(Key::Char));
    on(&shared, "Git with magit");

    // Every topic can be drawn, and its links go somewhere.
    says(&shared, &lisp, "drawn", "(every (lambda (topic) (stringp (%help-page topic nil))) (%help-topics))", "T");
    says(
        &shared,
        &lisp,
        "dead-links",
        "(let ((dead nil)
               (names (mapcan (lambda (topic) (cons (first topic) (%help-parts topic))) (%help-topics))))
           (labels ((walk (x)
                      (when (consp x)
                        (if (eq (first x) :link)
                            (let* ((to (second x)) (at (if (eql 0 (search \"*\" to)) 0 (search \"::*\" to))))
                              (unless (and (%help-follow to)
                                           (or (null at)
                                               (member (subseq to (+ at (if (eql at 0) 1 3))) names :test #'string-equal)))
                                (push to dead)))
                            (loop for rest on x do (walk (car rest)) while (listp (cdr rest)))))))
             (dolist (topic (%help-topics)) (walk (%help-blocks topic))))
           dead)",
        "NIL",
    );
}

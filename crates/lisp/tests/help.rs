//! `M-x help` (`SPC h h`): the user guide, then the Lisp reference, a heading at
//! a time.
//!
//! `%reference-sections` reads `docs/guide.org` and then `docs/reference.org`,
//! so what is pinned is the join between them. The guide comes first, so a bare
//! `RET` lands on its "Start here". Neither file's preamble leaks into a
//! section; the guide's title would otherwise end the reference's last section.
//! No heading appears twice, because `help` takes the first match and a
//! duplicate would hide the reference's section for good. A page opens, and the
//! key is bound by the library, so a config copied before the key existed still
//! has it.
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
    says(&shared, &lisp, "page", "(buffer-name)", "*help: Org*");
    says(&shared, &lisp, "text", "(subseq (buffer-string) 0 5)", "* Org");
}

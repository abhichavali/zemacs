//! `runtime/modes/git-gutter.lisp`: the changes git found, as Lisp sees them
//! and as keys act on them.
//!
//! No git runs here. The hunks are put on the buffer by hand, as
//! `crates/app/src/git_gutter.rs` puts them there, because what is being pinned
//! is this side of that: the shape of `(git-hunks)`, where `]c` and `[c` go,
//! that reverting is one undoable edit, and that staging leaves as a verb. What
//! git makes of a file is `crates/git/tests/repo.rs`.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, GitHunk, HunkKind, Key, Shared};

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        {
            let ed = shared.lock().unwrap();
            if let Some(v) = f(&ed) {
                return v;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}: {:#?}", ed.messages);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn press(shared: &Shared, lisp: &zemacs_lisp::Lisp, keys: &str) {
    for key in keys.chars() {
        // Bound first: in the `for` itself the lock would be held for its body.
        let cmds = shared.lock().unwrap().handle_key(Key::Char(key));
        for cmd in cmds {
            match cmd {
                EditorCommand::CallLisp(form) => lisp.eval(form),
                other => shared.lock().unwrap().apply(other),
            }
        }
    }
}

const TEXT: &str = "one\nTWO\nthree\nnew\nfive\n";

/// `two` changed, `new` added, and `four` gone from below `new`.
fn marked(shared: &Shared) {
    let hunk = |kind, start, end, old: &str| GitHunk { kind, start, end, old: old.into() };
    shared.lock().unwrap().buffer.git.hunks = vec![
        hunk(HunkKind::Changed, 4, 8, "two\n  \"2\"\n"),
        hunk(HunkKind::Added, 14, 18, ""),
        hunk(HunkKind::Deleted, 23, 23, "six\n"),
    ];
}

#[test]
fn hunks_are_read_moved_between_previewed_reverted_and_staged_from_lisp() {
    let runtime = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../runtime");
    let init = std::env::temp_dir().join(format!("zemacs-git-gutter-{}.lisp", std::process::id()));
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n\
             (dolist (f '(\"library\" \"modes/modes\" \"modes/which-key\" \"modes/git-gutter\"))\n\
               (load (format nil \"~a/~a.lisp\" {:?} f) :verbose nil :print nil))\n\
             (create-buffer \"a.txt\")\n(insert \"{TEXT}\")\n(goto-char 0)\n(message \"READY\")\n",
            runtime.canonicalize().unwrap(),
        ),
    )
    .unwrap();
    let (tx, rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init.clone());
    wait(&shared, "the init file", |ed| ed.messages.iter().any(|m| m == "READY").then_some(()));
    // Tagged with the question's number: the same answer twice would otherwise
    // be satisfied by the first.
    let asked = std::cell::Cell::new(0);
    let answers = |form: &str, want: &str| {
        asked.set(asked.get() + 1);
        let tag = format!("Q{}:", asked.get());
        lisp.eval(format!("(message (format nil \"{tag}~s\" {form}))"));
        let got = wait(&shared, form, |ed| ed.messages.iter().find_map(|m| m.strip_prefix(&tag).map(String::from)));
        assert_eq!(got, want, "{form}");
    };

    // --- nothing to say ---
    answers("(git-hunks)", "NIL");
    answers("(%query \"git-hunk-at\" 0 0)", "NIL");

    // --- the reader ---
    marked(&shared);
    answers(
        "(mapcar (lambda (h) (subseq h 0 5)) (git-hunks))",
        "((2 1 :CHANGED 4 8) (4 1 :ADDED 14 18) (5 0 :DELETED 23 23))",
    );
    // Quotes and newlines survive the trip.
    answers("(string= (sixth (first (git-hunks))) (format nil \"two~%  \\\"2\\\"~%\"))", "T");
    answers("(mapcar (lambda (l) (%query \"git-hunk-at\" l 0)) '(1 2 3 4 5))", "(NIL 0 NIL 1 2)");

    // --- moving, by key, and around the ends ---
    let line = |want: usize| {
        wait(&shared, &format!("line {want}"), |ed| (ed.buffer.cursor_line_col().0 + 1 == want).then_some(()))
    };
    for want in [2, 4, 5, 2] {
        press(&shared, &lisp, "]c");
        line(want);
    }
    for want in [5, 4, 2] {
        press(&shared, &lisp, "[c");
        line(want);
    }

    // --- the old text, with its indentation ---
    press(&shared, &lisp, " gp");
    let shown = wait(&shared, "the preview", |ed| ed.notice.as_ref().map(|n| (n.title.clone(), n.text.clone())));
    assert_eq!(shown, ("Was, at line 2".into(), "two\n  \"2\"".into()));

    // --- reverting: an edit, and one undo of it ---
    press(&shared, &lisp, " gr");
    wait(&shared, "the revert", |ed| {
        (ed.buffer.text.to_string() == "one\ntwo\n  \"2\"\nthree\nnew\nfive\n").then_some(())
    });
    press(&shared, &lisp, "u");
    assert_eq!(shared.lock().unwrap().buffer.text.to_string(), TEXT);
    // An addition is reverted by going, a deletion by coming back.
    marked(&shared);
    lisp.eval("(progn (goto-line 5) (git-revert-hunk) (goto-line 4) (git-revert-hunk))".into());
    wait(&shared, "both reverts", |ed| {
        (ed.buffer.text.to_string() == "one\nTWO\nthree\nfive\nsix\n").then_some(())
    });

    // --- staging and blame are asked of the app ---
    press(&shared, &lisp, " ga");
    let deadline = Instant::now() + Duration::from_secs(30);
    while rx.recv_deadline(deadline).expect("a git verb") != EditorCommand::Git("stage-hunk".into()) {}
    press(&shared, &lisp, " gb");
    wait(&shared, "blame on", |ed| ed.settings.inline_blame.then_some(()));

    // --- and it says why there is nothing to go to ---
    shared.lock().unwrap().buffer.git.clear();
    lisp.eval("(git-next-hunk)".into());
    wait(&shared, "the reason", |ed| {
        ed.messages.iter().any(|m| m == "no file behind this buffer").then_some(())
    });
    let _ = std::fs::remove_file(init);
}

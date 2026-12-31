//! `runtime/modes/magit.lisp` and `magit-commands.lisp`: the half of magit that
//! is a question, and the half that is a key.
//!
//! The interesting claim is the round trip, and it is the one a reader cannot
//! check by eye. A branch name is *data*, so it is asked for in the image; the
//! git command it goes into is run by Rust, and gets there as one
//! `EditorCommand::Git` carrying every argument in a string, with the ones a
//! person typed marked so that git never takes one for a switch. If the two
//! halves ever disagree about that spelling, `b b` checks out nothing.
//!
//! The other claim is about the tables: that a panel has no row with nothing
//! behind it, and that Magit's letters are on Magit's commands.
//!
//! The command channel is the boundary being asserted, so no command sent down it
//! is run; what is past it is `crates/app/src/magit/tests.rs`, and both together
//! `scripts/test_magit.py`. The *questions* do run git, and one of them is a
//! command that would lose work if its guard were broken, so the whole test
//! happens in a repository made for it and says so before it goes that far.
//!
//! Deliberately a single `#[test]`: `cl_boot` initialises a process-wide image.

use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Key, PromptKind, Shared};

const PATIENCE: Duration = Duration::from_secs(30);

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            let ed = shared.lock().unwrap();
            panic!(
                "timed out waiting for {what}\nmessages:\n  {}",
                ed.messages
                    .iter()
                    .rev()
                    .take(15)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n  ")
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_message(shared: &Shared, what: &str, pred: impl Fn(&str) -> bool) {
    wait(shared, what, |ed| {
        ed.messages.iter().any(|m| pred(m)).then_some(())
    });
}

fn says(shared: &Shared, lisp: &zemacs_lisp::Lisp, form: &str, want: &str) {
    lisp.eval(format!("(message (format nil \"~a\" {form}))"));
    wait(shared, &format!("{form} to answer {want:?}"), |ed| {
        ed.messages.iter().any(|m| m == want).then_some(())
    });
}

/// Type at the editor as the main loop does: core carries out what it can, and
/// anything aimed at the image goes to the image.
fn feed(shared: &Shared, lisp: &zemacs_lisp::Lisp, keys: &[Key]) {
    let mut forms = Vec::new();
    {
        let mut ed = shared.lock().unwrap();
        for &key in keys {
            for cmd in ed.handle_key(key) {
                match cmd {
                    EditorCommand::CallLisp(form) => forms.push(form),
                    other => ed.apply(other),
                }
            }
        }
    }
    for form in forms {
        lisp.eval(form);
    }
}

fn type_text(shared: &Shared, lisp: &zemacs_lisp::Lisp, text: &str) {
    let keys: Vec<Key> = text.chars().map(Key::Char).collect();
    feed(shared, lisp, &keys);
}

/// Wait for the Lisp prompt labelled `label`, and answer whether it completes.
fn wait_prompt(shared: &Shared, label: &str) -> bool {
    wait(shared, &format!("the {label:?} prompt"), |ed| {
        ed.prompt
            .as_ref()
            .and_then(|p| match p.kind {
                PromptKind::Lisp { completing, .. } if p.label == label => Some(completing),
                _ => None,
            })
    })
}

/// One key, the way `feed` types it, but answering what core made of it — the
/// commands a *binding* produces go back to the caller rather than down the
/// channel, so a key bound to a git verb is asserted on here.
fn press(shared: &Shared, lisp: &zemacs_lisp::Lisp, key: Key) -> Vec<EditorCommand> {
    let cmds = shared.lock().unwrap().handle_key(key);
    for cmd in &cmds {
        match cmd.clone() {
            EditorCommand::CallLisp(form) => lisp.eval(form),
            other => shared.lock().unwrap().apply(other),
        }
    }
    cmds
}

/// Drain the command channel until a git verb arrives, and answer with it.
fn wait_git(
    rx: &crossbeam_channel::Receiver<EditorCommand>,
    seen: &mut Vec<EditorCommand>,
    what: &str,
) -> String {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(EditorCommand::Git(verb)) = seen.iter().find(|c| matches!(c, EditorCommand::Git(_))) {
            let verb = verb.clone();
            seen.retain(|c| !matches!(c, EditorCommand::Git(_)));
            return verb;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}; got {seen:#?}"
        );
        if let Ok(c) = rx.recv_timeout(Duration::from_millis(100)) {
            seen.push(c);
        }
    }
}

/// What the image sends for a git command: its options, then its arguments, with
/// `~` for the mark on one that was typed.
fn argv(verb: &str) -> String {
    verb.replace('\u{1e}', "~").replace(['\u{1f}', '\u{1d}', '\u{1c}'], "|")
}

/// git by hand, in the repository made for this test.
fn git(repo: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(repo)
        .args(["-c", "user.name=Ada", "-c", "user.email=ada@example.com"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn what_is_typed_reaches_git_as_a_name_and_every_key_has_a_command() {
    let dir = std::env::temp_dir().join(format!("zemacs_test_magit-{}", std::process::id()));
    let repo = dir.join("repo");
    std::fs::create_dir_all(dir.join(".zemacs.d")).unwrap();
    std::fs::create_dir_all(&repo).unwrap();
    let repo = repo.canonicalize().unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "one"]);
    std::fs::write(repo.join("a.txt"), "two\n").unwrap();
    git(&repo, &["stash", "push", "-q"]);
    let runtime = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../runtime").canonicalize().unwrap();
    // The arguments somebody keeps for their panels are not this test's, and
    // neither is the repository it is compiled in.
    std::env::set_var("HOME", &dir);
    std::env::set_var("ZEMACS_RUNTIME", &runtime);
    std::env::set_current_dir(&repo).unwrap();
    let init = dir.join("init.lisp");
    let library = runtime.join("library.lisp");
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n(load {library:?} :verbose nil :print nil)\n(load-runtime-modules)\n\
             (message \"magit test init loaded\")\n"
        ),
    )
    .unwrap();

    let (tx, rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    let mut seen = Vec::new();
    wait_message(&shared, "the init file", |m| m == "magit test init loaded");
    let broken: Vec<String> = shared.lock().unwrap().messages.iter().filter(|m| m.contains("not loaded")).cloned().collect();
    assert!(broken.is_empty(), "{broken:?}");
    // Everything below is about this repository and no other.
    says(&shared, &lisp, r#"(magit-git "rev-parse" "--show-toplevel")"#, repo.to_str().unwrap());

    // --- the round trip -----------------------------------------------------
    //
    // A revision is asked for with a *picker*, and one that takes what was typed
    // when nothing in it matches, which is how a hash can be typed into it.
    lisp.eval("(magit-checkout)".into());
    assert!(wait_prompt(&shared, "Checkout: "), "a revision completes over the refs");
    type_text(&shared, &lisp, "zq-nowhere");
    feed(&shared, &lisp, &[Key::Enter]);
    assert_eq!(argv(&wait_git(&rx, &mut seen, "the checkout")), "run||checkout|~zq-nowhere");

    // A name beginning with a dash stays a name: it goes marked.
    lisp.eval(r#"(magit-run (list "branch" "-m" (typed " --force ")))"#.into());
    assert_eq!(argv(&wait_git(&rx, &mut seen, "the rename")), "run||branch|-m|~--force");

    // Lists are spliced and what is not there is left out, so that a command
    // reads as it runs; options for the running come before it.
    lisp.eval(r#"(magit-run-all (list (list "push" (list "-n" nil "-v") nil "origin") (list "gc")) :quiet t :ask "Sure?")"#.into());
    assert_eq!(argv(&wait_git(&rx, &mut seen, "two commands")), "run|quiet|ask=Sure?|push|-n|-v|origin|gc");

    // --- and the two ways of answering nothing ------------------------------
    //
    // Escape and an empty answer: neither may reach git, because a command
    // without its argument is another command.
    lisp.eval("(magit-merge-plain)".into());
    wait_prompt(&shared, "Merge: ");
    feed(&shared, &lisp, &[Key::Esc]);
    lisp.eval("(magit-branch-orphan)".into());
    wait_prompt(&shared, "Name for the branch with no history: ");
    type_text(&shared, &lisp, "   ");
    feed(&shared, &lisp, &[Key::Enter]);
    // Something that *does* answer, behind both of them in the queue: if either
    // had sent a command it would be ahead of this one.
    lisp.eval(r#"(magit-run (list "gc"))"#.into());
    assert_eq!(argv(&wait_git(&rx, &mut seen, "the last one")), "run||gc");

    // --- asking git ----------------------------------------------------------
    //
    // `magit-git` waits for an answer, and is no way round the question that a
    // command which loses work is owed: it does not run one at all.
    says(&shared, &lisp, r#"(list :no (magit-git "rev-parse" "--verify" "zq-nowhere"))"#, "(NO NIL)");
    says(&shared, &lisp, r#"(list :refused (magit-git "stash" "clear"))"#, "(REFUSED NIL)");
    assert_eq!(git(&repo, &["stash", "list"]).lines().count(), 1, "the stash is still there");

    // --- the tables ---------------------------------------------------------
    //
    // Every row of every panel, and every key of the page, has something behind
    // it: a function, another panel, or a verb core knows.
    let known: Vec<String> = zemacs_core::evil::BUILTIN_COMMANDS.iter().map(|c| format!("{c:?}")).collect();
    let known = known.join(" ");
    says(
        &shared,
        &lisp,
        &format!(
            r#"(let ((bad nil) (n 0))
                 (flet ((look (where name)
                          (incf n)
                          (unless (or (fboundp (intern (string-upcase name) :zemacs))
                                      (gethash name *transients*)
                                      (member name '({known}) :test #'string=))
                            (push (list where name) bad))))
                   (maphash (lambda (panel def)
                              (dolist (group (cddr def))
                                (dolist (row (remove-if-not #'consp (rest group)))
                                  (unless (stringp (third row)) (look panel (string-downcase (string (third row))))))))
                            *transients*)
                   (dolist (b (key-bindings))
                     (when (and (member (first b) '("magit" "magit-mode") :test #'string=)
                                (every (lambda (c) (or (alphanumericp c) (find c "-%"))) (third b)))
                       (look (second b) (third b)))))
                 (list :rows (> n 300) :nothing-behind bad))"#
        ),
        "(ROWS T NOTHING-BEHIND NIL)",
    );
    // Magit's letters, on Magit's commands, by Magit's names. The keys that are
    // not Magit's are the ones vim's motions have, and are listed in the guide.
    for (key, command) in [
        ("A", "magit-cherry-pick"),
        ("b", "magit-branch"),
        ("B", "magit-bisect"),
        ("c", "magit-commit"),
        ("d", "magit-diff"),
        ("f", "magit-fetch"),
        ("F", "magit-pull"),
        ("l", "magit-log"),
        ("m", "magit-merge"),
        ("M", "magit-remote"),
        ("o", "magit-submodule"),
        ("P", "magit-push"),
        ("r", "magit-rebase"),
        ("t", "magit-tag"),
        ("T", "magit-notes"),
        ("V", "magit-revert"),
        ("W", "magit-patch"),
        ("w", "magit-am"),
        ("X", "magit-reset"),
        ("z", "magit-stash"),
        ("Z", "magit-worktree"),
        ("!", "magit-run-command"),
        ("?", "magit-dispatch"),
        ("s", "magit-stage"),
        ("u", "magit-unstage"),
        ("x", "magit-discard"),
        ("$", "magit-process"),
        ("y r", "magit-show-refs"),
    ] {
        says(
            &shared,
            &lisp,
            &format!(
                r#"(list {key:?} (third (find-if (lambda (b) (and (search "magit" (first b)) (string= (second b) {key:?}))) (key-bindings))))"#
            ),
            &format!("({key} {command})"),
        );
    }

    // --- git-rebase-mode edits the todo list ---------------------------------
    //
    // A buffer of the mode, holding what `r i` would have opened. The keys are
    // ordinary edits of ordinary text: `s` rewrites the first word and moves
    // down, `M-k` swaps two lines, and `C-c C-c` is the verb that hands the
    // buffer back — which is the last thing this file can see of it.
    lisp.eval(
        r#"(progn (create-buffer "todo")
                  (insert (format nil "pick 1111111 first~%pick 2222222 second~%~%# legend~%"))
                  (set-major-mode "git-rebase-mode")
                  (goto-line 1))"#
            .into(),
    );
    wait(&shared, "the todo buffer", |ed| {
        (ed.buffer.major_mode == "git-rebase-mode" && ed.buffer.text.to_string().starts_with("pick"))
            .then_some(())
    });
    shared.lock().unwrap().mode = zemacs_core::Mode::Normal;
    press(&shared, &lisp, Key::Char('s'));
    says(&shared, &lisp, "(line-string 1)", "squash 1111111 first");
    says(&shared, &lisp, "(line-number)", "2");
    // Moving the step: the two lines trade places and point follows.
    press(&shared, &lisp, Key::Meta('k'));
    says(&shared, &lisp, "(line-string 1)", "pick 2222222 second");
    says(&shared, &lisp, "(line-string 2)", "squash 1111111 first");
    says(&shared, &lisp, "(line-number)", "1");
    // ...but never into the legend, which git does not read.
    press(&shared, &lisp, Key::Meta('k'));
    says(&shared, &lisp, "(line-string 1)", "pick 2222222 second");
    // A letter on a comment line is refused rather than making it a step.
    lisp.eval("(goto-line 4)".into());
    says(&shared, &lisp, "(line-number)", "4");
    press(&shared, &lisp, Key::Char('d'));
    says(&shared, &lisp, "(line-string 4)", "# legend");
    // The two keys that end it are the two verbs, and nothing else may run
    // on `C-c C-c` here — not `eval-dwim`, which is what it is everywhere else.
    press(&shared, &lisp, Key::Ctrl('c'));
    let cmds = press(&shared, &lisp, Key::Ctrl('c'));
    assert!(
        cmds.iter().any(|c| *c == EditorCommand::Git("rebase-finish".into())),
        "C-c C-c hands the list to git: {cmds:?}"
    );
    press(&shared, &lisp, Key::Ctrl('c'));
    let cmds = press(&shared, &lisp, Key::Ctrl('k'));
    assert!(
        cmds.iter().any(|c| *c == EditorCommand::Git("rebase-cancel".into())),
        "C-c C-k throws it away: {cmds:?}"
    );
}

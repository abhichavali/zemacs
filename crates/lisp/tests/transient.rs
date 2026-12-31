//! `runtime/modes/transient.lisp`: panels of switches, defined as data.
//!
//! The keys of a panel are answered in core, whose own tests say how
//! (`crates/core/src/transient.rs`). What is here is the seam: that a definition
//! arrives there as it was written, that a command run from a panel can ask what
//! was on when its key was pressed, that an option's value is asked for in the
//! image and lands back in the panel, and that a config's one line adds a row.
//!
//! Deliberately a single `#[test]`: `cl_boot` initialises a process-wide image.

use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Key, PromptKind, Shared};

const PATIENCE: Duration = Duration::from_secs(20);

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            let ed = shared.lock().unwrap();
            let last: Vec<_> = ed.messages.iter().rev().take(8).cloned().collect();
            panic!("timed out waiting for {what}\nmessages:\n  {}\npanel: {:?}", last.join("\n  "), ed.transient_panel());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn says(shared: &Shared, lisp: &zemacs_lisp::Lisp, form: &str, want: &str) {
    lisp.eval(format!("(message (format nil \"~s\" {form}))"));
    wait(shared, &format!("{form} to answer {want:?}"), |ed| ed.messages.iter().any(|m| m == want).then_some(()));
}

/// Keys as the main loop delivers them: core carries out what it can, and what is
/// for the image goes to the image.
fn press(shared: &Shared, lisp: &zemacs_lisp::Lisp, keys: &str) {
    for c in keys.chars() {
        let key = if c == '\n' { Key::Enter } else if c == '\u{1b}' { Key::Esc } else { Key::Char(c) };
        let cmds = shared.lock().unwrap().handle_key(key);
        for cmd in cmds {
            match cmd {
                EditorCommand::CallLisp(form) => lisp.eval(form),
                other => shared.lock().unwrap().apply(other),
            }
        }
    }
}

/// The panel that is open, as `KEY LABEL ARG` lines with a `*` on what is on.
fn rows(ed: &Editor) -> Vec<String> {
    let Some(panel) = ed.transient_panel() else { return Vec::new() };
    let all = panel.groups.iter().flat_map(|(_, rows)| rows);
    all.map(|r| format!("{}{} {} {}", if r.on { "*" } else { "" }, r.key, r.label, r.arg).trim().to_string()).collect()
}

fn shows(shared: &Shared, row: &str) {
    wait(shared, &format!("the row {row:?}"), |ed| rows(ed).iter().any(|r| r == row).then_some(()));
}

#[test]
fn a_panel_written_as_data_keeps_its_switches_and_hands_them_to_a_command() {
    let dir = std::env::temp_dir().join(format!("zemacs_test_transient-{}", std::process::id()));
    std::fs::create_dir_all(dir.join(".zemacs.d")).unwrap();
    let runtime = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../runtime").canonicalize().unwrap();
    // Arguments are kept in the home directory, and this test keeps some.
    std::env::set_var("HOME", &dir);
    std::env::set_var("ZEMACS_RUNTIME", &runtime);
    let saved = dir.join(".zemacs.d/transients.lisp");
    std::fs::write(&saved, "(\"brew\" \"--hot\" \"--size=small\")\n").unwrap();
    let init = dir.join("init.lisp");
    let library = runtime.join("library.lisp");
    std::fs::write(
        &init,
        format!(
            r#"(in-package :zemacs)
(load {library:?} :verbose nil :print nil)
(load-runtime-modules)
(define-transient brew "Brew"
  ("Arguments"
   ("- h" "Hot" "--hot")
   ("- s" "Size" "--size=" :choices ("small" "large"))
   ("- n" "Name" "--name="))
  ("Make"
   ("t" "tea" brew-tea)
   ("q q" "" brew-tea)
   ("p" "a pause" brew-pause :stay t))
  ("Later" :when "brewing"
   ("a" "Abort" brew-tea)))
(defun brew-tea () (message (format nil "tea ~s" (transient-args 'brew))))
(defun brew-pause () (message (format nil "pause ~s" (transient-value (transient-args 'brew) "--size="))))
(define-key-everywhere "C-c b" "brew")
(message "transient test init loaded")
"#
        ),
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    wait(&shared, "the init file", |ed| ed.messages.iter().any(|m| m == "transient test init loaded").then_some(()));
    let said = |want: &str| wait(&shared, want, |ed| ed.messages.iter().any(|m| m == want).then_some(()));
    let open = || {
        let cmds = shared.lock().unwrap().run_action("brew");
        for cmd in cmds {
            shared.lock().unwrap().apply(cmd);
        }
        wait(&shared, "the panel", |ed| ed.transient_panel().map(|_| ()));
    };

    // It opens with what was saved by the last session, says which of its
    // arguments are on, and leaves out the row with no words and the group whose
    // time it is not.
    open();
    shows(&shared, "*- h Hot --hot");
    shows(&shared, "*- s Size --size=small");
    let all = rows(&shared.lock().unwrap());
    assert_eq!(all.len(), 5, "{all:?}");

    // A switch goes off and the panel stays; an option that is on goes off too,
    // and asks for its value when it is off.
    press(&shared, &lisp, "-h");
    shows(&shared, "- h Hot --hot");
    press(&shared, &lisp, "-s");
    shows(&shared, "- s Size --size=");
    press(&shared, &lisp, "-n");
    wait(&shared, "the question", |ed| matches!(ed.prompt.as_ref()?.kind, PromptKind::Lisp { .. }).then_some(()));
    press(&shared, &lisp, "Earl Grey\n");
    shows(&shared, "*- n Name --name=Earl Grey");

    // A command runs with what was on, and by a key that is not shown as well.
    press(&shared, &lisp, "t");
    said(r#"tea ("--name=Earl Grey")"#);
    assert!(shared.lock().unwrap().transient_panel().is_none(), "the panel is done with");
    // Run any other way it takes what is saved.
    lisp.eval("(brew-tea)".into());
    said(r#"tea ("--hot" "--size=small")"#);

    // One that stays leaves the panel up; Escape puts it away.
    open();
    press(&shared, &lisp, "p");
    said(r#"pause "small""#);
    assert!(shared.lock().unwrap().transient_panel().is_some());
    press(&shared, &lisp, "\u{1b}");
    assert!(shared.lock().unwrap().transient_panel().is_none());

    // A group for a time shows up when that is the time.
    lisp.eval(r#"(%do "transient-context" "brewing" 0 0)"#.into());
    open();
    shows(&shared, "a Abort");
    press(&shared, &lisp, "\u{1b}");

    // A config's one line: a row at the end of a group, one after a key, one in
    // the place of another, and one taken out.
    lisp.eval(
        r#"(progn (transient-append-suffix 'brew "Make" '("w" "water" brew-tea))
                  (transient-append-suffix 'brew "- h" '("- m" "With milk" "--milk"))
                  (transient-append-suffix 'brew "Make" '("t" "green tea" brew-tea))
                  (transient-remove-suffix 'brew "p"))"#
            .into(),
    );
    says(&shared, &lisp, r#"(list :done (hash-table-p *transients*))"#, "(:DONE T)");
    open();
    let all = rows(&shared.lock().unwrap());
    let keys: Vec<&str> = all.iter().filter(|r| !r.starts_with("a ")).map(|r| r.trim_start_matches('*')).collect();
    assert_eq!(keys, ["- h Hot --hot", "- m With milk --milk", "- s Size --size=small", "- n Name --name=", "w water", "t green tea"]);

    // What is kept is in the file, and nobody else's lines are lost from it.
    press(&shared, &lisp, "-m");
    lisp.eval(r#"(%transient-keep (list "brew" "--milk") t)"#.into());
    said("saved: --milk");
    let text = std::fs::read_to_string(&saved).unwrap();
    assert!(text.contains(r#"("brew" "--milk")"#), "{text}");
}

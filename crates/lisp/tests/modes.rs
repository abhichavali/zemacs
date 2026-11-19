//! Headless proof of the major/minor mode machinery in `runtime/modes/`.
//!
//! All of it is Common Lisp on top of the primitives the editor already
//! exports, so the only way to check it is to run the real image against a real
//! [`Editor`] and watch the settings move — which is what this does.
//!
//! One thing the app normally does has to be done here by hand. Core does not
//! call Lisp; it records that a mode hook is *due* in `Editor::pending_hooks`,
//! and the main loop drains that and asks the image to run each one. There is
//! no main loop in a test, so [`pump`] is that loop, spelled the same way.
//!
//! Deliberately a single `#[test]`, for the same reason `eval.rs` is: `cl_boot`
//! initialises a process-wide Lisp image, so there is exactly one `spawn` per
//! test binary.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, LineOverflow, Shared};

const PATIENCE: Duration = Duration::from_secs(20);

/// Poll the shared editor until `f` answers, or give up. Everything the image
/// does is asynchronous, so every assertion about editor state is a wait.
fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            // One lock for the whole report: `Mutex` is not reentrant, so two
            // of these live in one expression would hang instead of failing.
            let ed = shared.lock().unwrap();
            let seen = &ed.messages[ed.messages.len().saturating_sub(8)..];
            panic!(
                "timed out waiting for {what}; status={:?} major={:?} minor={:?} last={seen:#?}",
                ed.status, ed.buffer.major_mode, ed.buffer.minor_modes,
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_message(shared: &Shared, what: &str, pred: impl Fn(&str) -> bool) {
    wait(shared, what, |ed| {
        ed.messages.iter().any(|m| pred(m)).then_some(())
    })
}

/// How many messages have been produced, for "nothing after this point said X".
fn mark(shared: &Shared) -> usize {
    shared.lock().unwrap().messages.len()
}

fn messages_since(shared: &Shared, from: usize) -> Vec<String> {
    shared.lock().unwrap().messages[from..].to_vec()
}

/// The last `n` messages, for failure reports.
fn last_messages(shared: &Shared, n: usize) -> Vec<String> {
    let all = &shared.lock().unwrap().messages;
    all[all.len().saturating_sub(n)..].to_vec()
}

/// How many messages equal `text`, over the whole run. An exit hook that fires
/// twice is as wrong as one that never fires.
fn count(shared: &Shared, text: &str) -> usize {
    shared
        .lock()
        .unwrap()
        .messages
        .iter()
        .filter(|m| *m == text)
        .count()
}

/// Stand in for the application's main loop: hand every pending mode hook to
/// the image, guarded by `fboundp` so a mode with no hook is silence. Copied
/// from `crates/app/src/readers.rs` on purpose — if that dispatch changes shape,
/// this test should have to change with it.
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

#[test]
fn modes_are_built_in_lisp() {
    // The entry point, canonicalised: `load` inside it resolves its sibling
    // through `*load-truename*`, and this is what proves that works from an
    // arbitrary working directory.
    let entry = std::fs::canonicalize(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/modes/modes.lisp"),
    )
    .expect("runtime/modes/modes.lisp must exist");

    let init = std::env::temp_dir()
        .join(format!("zemacs_test_modes_init-{}.lisp", std::process::id()));
    std::fs::write(
        &init,
        format!(
            r#"(in-package :zemacs)
(load {:?} :verbose nil :print nil)

;; The exit hook is the user's to write — the machinery only fires it.
(defun org-mode-exit-hook () (message "left org-mode"))

;; A mode of our own, to prove the entry body runs, that a child inherits its
;; parent's keys, and that a stranger is not mistaken for a relative.
(define-derived-mode test-mode prog-mode (message "test-mode body"))

;; The shipped minor mode declares a setting and needs no code; this one is the
;; other kind.
(define-minor-mode test-minor "A minor mode with both bodies."
  (:on  (message "test-minor on"))
  (:off (message "test-minor off")))

;; `point-moved-hook' is the editor's second report about a buffer, and
;; `modes.lisp' is where the list and the function that walks it live. The
;; application queues the hook by name when the cursor offset changes; the test
;; below queues it by hand, which is the same route.
(defun test-motion () (message "point moved"))
(pushnew 'test-motion *point-moved-functions*)

(message "modes test init loaded")
"#,
            entry.display().to_string()
        ),
    )
    .unwrap();

    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = Arc::new(zemacs_lisp::spawn(tx, shared.clone(), init));
    pump(shared.clone(), lisp.clone());

    let at = mark(&shared);
    wait_message(&shared, "the mode files to load", |m| {
        m == "modes test init loaded"
    });
    let tail = messages_since(&shared, at);
    assert!(
        !tail.iter().any(|m| m.contains("error")),
        "runtime/modes must load cleanly; got {tail:#?}"
    );

    // --- the baseline is whatever the config last set globally ---------------
    //
    // These settings are global in the editor and none of them has a reader, so
    // the Lisp side wraps the primitive to record what it was asked for. If the
    // wrap failed, this still passes — the point of it is the revert below.
    lisp.eval("(set-relative-line-numbers t)".into());
    wait(&shared, "a global setting to still reach the editor", |ed| {
        ed.settings.relative_line_numbers.then_some(())
    });

    // --- a mode-local setting applies... -------------------------------------
    //
    // Wrapping comes from `text-mode`, which `org-mode` derives from. Nothing
    // claims relative numbering any more, so the global `t` above reaches org
    // too — which is the point of the claim having been dropped: a mode may
    // decide what only it can know, and "do I want relative numbers" is not
    // that.
    // Org's own two claims come along with it: no gutter, and a measure to
    // centre the text in. Both are what make an org buffer look like a page
    // rather than like every other buffer, and both are settings the *editor*
    // holds one of — so a claim is the only way a mode can have its own.
    lisp.eval("(org-mode)".into());
    wait(&shared, "org-mode's settings", |ed| {
        (ed.buffer.major_mode == "org-mode"
            && ed.settings.line_overflow == LineOverflow::Wrap
            && ed.settings.text_width == 80
            && ed.settings.relative_line_numbers)
            .then_some(())
    });

    // The gutter is *not* among them, and deliberately: it is decided per
    // buffer rather than claimed per mode, because it is drawn per pane and two
    // panes must be able to disagree. So it does not move the editor-wide flag
    // at all — it moves this buffer's.
    {
        let ed = shared.lock().unwrap();
        assert!(ed.settings.line_numbers, "org must not touch the global flag");
        assert_eq!(ed.buffer.line_numbers, Some(true), "no policy set yet");
    }
    lisp.eval(r#"(set-no-gutter-modes '("org-mode"))"#.into());
    wait(&shared, "the gutter policy to reach this buffer", |ed| {
        (ed.buffer.line_numbers == Some(false)).then_some(())
    });
    // Setting the list *replaces* it, so a config reload is idempotent and
    // taking a mode out gives the gutter back to buffers already open. Checked
    // without changing mode, because the exit-hook count below is an assertion
    // about how many departures happened and an extra one here would break it.
    lisp.eval(r#"(set-no-gutter-modes '("text-mode"))"#.into());
    wait(&shared, "the policy to be replaced, not added to", |ed| {
        (ed.buffer.line_numbers == Some(true)).then_some(())
    });
    lisp.eval(r#"(set-no-gutter-modes '("org-mode"))"#.into());
    wait(&shared, "org back on the list", |ed| {
        (ed.buffer.line_numbers == Some(false)).then_some(())
    });

    // A list of more than one, because the shipped `init.lisp` passes four and
    // the C side flattens it with `format` before the envelope — one string,
    // space-separated. The mode under test is deliberately *last*, so a format
    // call that dropped or truncated the tail would read as "org is not on the
    // list" rather than as nothing at all.
    lisp.eval(r#"(set-no-gutter-modes '("text-mode" "prog-mode" "org-mode"))"#.into());
    wait(&shared, "the last entry of a longer list", |ed| {
        (ed.buffer.line_numbers == Some(false)).then_some(())
    });
    // ...and the same length of list without it gives the gutter back, so the
    // answer above came from the list's contents and not from its size.
    lisp.eval(r#"(set-no-gutter-modes '("text-mode" "prog-mode" "conf-mode"))"#.into());
    wait(&shared, "a longer list org is not on", |ed| {
        (ed.buffer.line_numbers == Some(true)).then_some(())
    });
    lisp.eval(r#"(set-no-gutter-modes '("org-mode"))"#.into());
    wait(&shared, "org back on the list once more", |ed| {
        (ed.buffer.line_numbers == Some(false)).then_some(())
    });

    // --- ...and reverts on the way out --------------------------------------
    //
    // The whole point. `fundamental-mode` says nothing about any of these:
    // wrapping goes back to the editor default, the full-width measure comes
    // back, and relative numbering is still the `t` the config asked for, never
    // the factory `nil`. (The gutter is checked above; it is not a claim.)
    lisp.eval("(fundamental-mode)".into());
    wait(&shared, "org-mode's settings to revert", |ed| {
        (ed.buffer.major_mode == "fundamental-mode"
            && ed.settings.line_overflow == LineOverflow::Truncate
            && ed.settings.text_width == 0
            && ed.settings.relative_line_numbers)
            .then_some(())
    });

    // --- the exit hook fired, exactly once ----------------------------------
    wait_message(&shared, "org-mode-exit-hook", |m| m == "left org-mode");
    // Re-entering and leaving again is one more, never two: the hook is driven
    // by a *change* of mode, and entering a mode you are already in is not one.
    lisp.eval("(org-mode)".into());
    wait(&shared, "org-mode again", |ed| {
        (ed.settings.line_overflow == LineOverflow::Wrap).then_some(())
    });
    lisp.eval("(org-mode)".into());
    lisp.eval("(fundamental-mode)".into());
    wait(&shared, "fundamental-mode again", |ed| {
        (ed.settings.line_overflow == LineOverflow::Truncate).then_some(())
    });
    // Settle: the last hook has landed, so nothing more is in flight.
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        count(&shared, "left org-mode"),
        2,
        "one exit per departure — no more, and no less; got {:#?}",
        last_messages(&shared, 12)
    );


    // --- inheritance --------------------------------------------------------
    //
    // `derived-mode-p` answers about a mode you name, and about the live
    // buffer's when you do not.
    lisp.eval(
        r#"(message (format nil "~a ~a ~a ~a"
                            (derived-mode-p 'prog-mode "rust-mode")
                            (derived-mode-p 'text-mode "rust-mode")
                            (derived-mode-p 'prog-mode "test-mode")
                            (derived-mode-p 'prog-mode)))"#
            .into(),
    );
    wait_message(&shared, "derived-mode-p", |m| {
        m == "prog-mode NIL prog-mode NIL"
    });
    // A mode is derived from itself, the way it is in Emacs.
    lisp.eval(r#"(message (format nil "~a" (derived-mode-p 'org-mode "org-mode")))"#.into());
    wait_message(&shared, "a mode is its own ancestor", |m| m == "org-mode");

    // The entry body ran, and ran under the mode's own name.
    lisp.eval("(test-mode)".into());
    wait_message(&shared, "the mode body", |m| m == "test-mode body");
    // ...and it inherited `prog-mode`'s claim on line overflow, so a mode that
    // declares nothing of its own still gets its parent's settings.
    wait(&shared, "prog-mode's settings in a child", |ed| {
        (ed.buffer.major_mode == "test-mode" && ed.settings.line_overflow == LineOverflow::Truncate)
            .then_some(())
    });

    // --- a minor mode toggles, and its bodies run ---------------------------
    lisp.eval("(test-minor)".into());
    wait(&shared, "test-minor on", |ed| {
        ed.buffer
            .minor_modes
            .contains(&"test-minor".to_string())
            .then_some(())
    });
    wait_message(&shared, "the :on body", |m| m == "test-minor on");
    lisp.eval("(test-minor)".into());
    wait(&shared, "test-minor off", |ed| {
        ed.buffer.minor_modes.is_empty().then_some(())
    });
    wait_message(&shared, "the :off body", |m| m == "test-minor off");

    // The shipped one claims a setting instead, and claims it over the major
    // mode's — `test-mode` inherits "truncate" from `prog-mode`, and a minor
    // mode is resolved after the major one.
    lisp.eval("(visual-line)".into());
    wait(&shared, "visual-line to wrap", |ed| {
        (ed.settings.line_overflow == LineOverflow::Wrap
            && ed.buffer.minor_modes.contains(&"visual-line".to_string()))
        .then_some(())
    });
    lisp.eval("(visual-line)".into());
    wait(&shared, "visual-line to release the setting", |ed| {
        (ed.settings.line_overflow == LineOverflow::Truncate && ed.buffer.minor_modes.is_empty())
            .then_some(())
    });

    // --- enable-minor-mode, the switch a mode hook can call ------------------
    //
    // The toggle above is what a *key* runs. This is what a mode hook runs, and
    // the difference is the whole reason it exists: a hook fires on every entry
    // into the mode, so calling the toggle from one would switch the minor mode
    // back off the second time round. Four modes wrote the guard out by hand
    // before this did it once.
    //
    // Idempotent, and it says which of the two it did: T on the call that
    // switched it on, NIL on every call after that.
    lisp.eval(
        r#"(message (format nil "~a ~a ~a"
                            (and (enable-minor-mode 'test-minor) t)
                            (and (enable-minor-mode 'test-minor) t)
                            (and (minor-mode-p 'test-minor) t)))"#
            .into(),
    );
    wait_message(&shared, "enable-minor-mode", |m| m == "T NIL T");
    // Counting `"test-minor on"` proves the other two things at once, because
    // the `:on` body and the toggle's own announcement happen to print the same
    // sentence. The toggle above logged it twice — once as the body, once as
    // the announcement. `enable-minor-mode` has now added exactly one: it runs
    // the `:on` body, which a bare `set-minor-mode` skips and which is why the
    // two tutor call sites that used the primitive come here instead; and it is
    // *silent*, so a mode that came on because you opened a file does not talk
    // over the message its hook is about to print. Four would mean it announced
    // itself, and the second call turning the mode off would have made it five.
    assert_eq!(
        shared
            .lock()
            .unwrap()
            .messages
            .iter()
            .filter(|m| *m == "test-minor on")
            .count(),
        3,
        "twice from the toggle, once more from enable-minor-mode's :on body"
    );
    lisp.eval("(test-minor)".into());
    wait(&shared, "test-minor off again", |ed| {
        (!ed.buffer.minor_modes.contains(&"test-minor".to_string())).then_some(())
    });

    // --- choosing a mode from the filename ----------------------------------
    lisp.eval(
        r#"(message (format nil "~a ~a ~a"
                            (auto-mode-for "/tmp/notes.TXT")
                            (auto-mode-for "/src/README")
                            (auto-mode-for nil)))"#
            .into(),
    );
    // Case-insensitive, and a bare filename matches as a suffix of its path.
    wait_message(&shared, "auto-mode-for", |m| {
        m == "text-mode text-mode NIL"
    });

    // End to end: opening a file the editor has no grammar for lands in
    // `fundamental-mode`, whose hook consults the alist and moves it on.
    {
        let mut ed = shared.lock().unwrap();
        ed.load(
            "prose\n",
            Some(PathBuf::from("/tmp/zemacs_test_modes.txt")),
            None,
        );
        assert_eq!(
            ed.buffer.major_mode, "fundamental-mode",
            "core has no language for .txt, so this is the mode Lisp has to fix"
        );
    }
    wait(&shared, "auto-mode-alist to pick text-mode", |ed| {
        (ed.buffer.major_mode == "text-mode" && ed.settings.line_overflow == LineOverflow::Wrap)
            .then_some(())
    });

    // --- inherited keymaps --------------------------------------------------
    //
    // The editor's mode keymap is keyed by the exact mode name and knows
    // nothing about inheritance, so `define-mode-key` has to re-issue a
    // parent's bindings under every child's name — including a child defined
    // after the binding was made, which `test-mode` is.
    {
        let ed = shared.lock().unwrap();
        let bound = |mode: &str, keys: &str| {
            ed.mode_keymap
                .get(&(mode.to_string(), keys.to_string()))
                .cloned()
        };
        for mode in ["prog-mode", "rust-mode", "lisp-mode", "test-mode"] {
            assert_eq!(
                bound(mode, "SPC t w").as_deref(),
                Some("visual-line"),
                "prog-mode's binding should reach {mode}"
            );
        }
        assert_eq!(
            bound("text-mode", "SPC t w"),
            None,
            "a mode outside the family must not inherit the binding"
        );
        assert_eq!(
            bound("lisp-mode", "SPC m e").as_deref(),
            Some("lisp-eval-dwim"),
            "lisp-mode's own binding"
        );
        assert_eq!(
            bound("rust-mode", "SPC m e"),
            None,
            "a sibling's binding is not inherited"
        );

        // Every mode registers itself with M-x, without waiting for
        // `refresh-commands` — this init file never calls it.
        for wanted in ["org-mode", "rust-mode", "fundamental-mode", "visual-line"] {
            assert!(
                ed.commands.iter().any(|c| c == wanted),
                "M-x must offer {wanted}; got {:?}",
                ed.commands
            );
        }
    }

    // --- the cursor-movement hook -------------------------------------------
    //
    // The half of it that lives in the image: a name queued on `pending_hooks`
    // reaches `point-moved-hook`, which walks `*point-moved-functions*`. The
    // application's half — noticing that `buffer.cursor` moved and queueing the
    // name — is one comparison in the main loop and has no test binary to live
    // in, which is the same place `after-change-hook` has always been.
    shared
        .lock()
        .unwrap()
        .pending_hooks
        .push("point-moved-hook".into());
    wait_message(&shared, "point-moved-hook to reach its functions", |m| {
        m == "point moved"
    });

    // --- a setting nothing knows about is reported, not silently dropped ----
    let at = mark(&shared);
    lisp.eval("(set-mode-local 'org-mode 'bogus 1)".into());
    wait_message(&shared, "a rejected mode setting", |m| {
        m.contains("no such mode setting")
    });
    let tail = messages_since(&shared, at);
    assert!(
        !tail.iter().any(|m| m.contains("lisp error")),
        "a typo in a config should be a message, not an error; got {tail:#?}"
    );

    // --- and all of it survives the shipped config being loaded on top ------
    //
    // `runtime/init.lisp` hand-writes `org-mode-hook`, `fundamental-mode-hook`
    // and `rust-mode-hook`, which are three of the functions
    // `define-derived-mode` generates. Last definition wins, so the order the
    // init file loads this in is not a detail: loading it *after* those DEFUNs
    // is what keeps the machinery attached. This is that order, and it has to
    // leave the modes working — including the settings baseline, which init
    // sets globally before the reload.
    let shipped = std::fs::canonicalize(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/init.lisp"),
    )
    .expect("runtime/init.lisp must exist");
    lisp.eval(format!(
        "(load {:?} :verbose nil :print nil)",
        shipped.display().to_string()
    ));
    lisp.eval(format!(
        "(load {:?} :verbose nil :print nil)",
        entry.display().to_string()
    ));
    lisp.eval("(set-relative-line-numbers t)".into());
    // What is being proved is that a *global* setting survives the reload — that
    // the wrapper in `modes.lisp` still records a baseline after the config has
    // been read on top of it. Any wrapped setting demonstrates that, so this
    // uses the one the test itself asked for.
    //
    // It deliberately does *not* assert the shipped point size. That is a
    // preference: somebody changing `*font-size*` in their own config is not a
    // regression, and a test that fails when they do is a test that punishes
    // editing the config it is meant to be checking. It failed exactly that way
    // once already.
    wait(&shared, "the shipped config to have loaded", |ed| {
        ed.settings.relative_line_numbers.then_some(())
    });

    // The shipped config read all the way to the end, and its org block is
    // wired to the two hooks. Named individually rather than checked by
    // "no error in the messages": a form near the foot of a 900-line file can
    // fail to be reached without anything anywhere saying so, and the settings
    // asserted above are all set in its first hundred lines.
    lisp.eval(
        r#"(message (format nil "~a"
                            (and (fboundp 'org-latex-preview-new)
                                 (member 'org-latex-note-change *after-change-functions*)
                                 (member 'org-latex-maybe-preview *point-moved-functions*)
                                 t)))"#
            .into(),
    );
    wait_message(&shared, "org's automatic previews to be wired up", |m| {
        m == "T"
    });

    // --- one contested key, one winner, in a derived mode too ----------------
    //
    // `org-fold.lisp` and `org-table.lisp` both claim TAB in `org-mode`, and the
    // declaration that loads last is the live one: `org-table-tab`, the
    // dispatcher that hands the key on to `org-cycle` when point is not in a
    // table. A mode *derived* from org has to agree about that, and it did not
    // — `%inherit-mode-keys` replayed an ancestor's declarations off a list
    // `define-mode-key` PUSHes onto, so the oldest claim was written last and
    // `org-frozen-mode` ran the binding `org-mode` had already dropped.
    //
    // Read straight out of the editor's mode keymap, which is the same table
    // `normal_key` looks a key up in, so this is the dispatch itself rather than
    // a restatement of the Lisp.
    {
        let ed = shared.lock().unwrap();
        let bound = |mode: &str, keys: &str| {
            ed.mode_keymap
                .get(&(mode.to_string(), keys.to_string()))
                .cloned()
        };
        assert_eq!(
            bound("org-mode", "<tab>").as_deref(),
            Some("org-table-tab"),
            "the last declaration of TAB is the one org-mode runs"
        );
        assert_eq!(
            bound("org-mode", "<backtab>").as_deref(),
            Some("org-table-backtab"),
            "...and of S-TAB"
        );
        // ...and a child may still differ where it says so — which is the whole
        // point of the split between `define-mode-key` and `define-key`, and
        // `org-frozen.lisp` says so on all three of org-table's dispatchers.
        // Each has a table half that `replace-region`s and then moves point to
        // where it wrote; on a frozen page the write is refused and the move is
        // not, so point ends up describing a rewrite that never happened.
        assert_eq!(
            bound("org-frozen-mode", "<tab>").as_deref(),
            Some("org-cycle")
        );
        assert_eq!(
            bound("org-frozen-mode", "<backtab>").as_deref(),
            Some("org-global-cycle")
        );
        assert_eq!(
            bound("org-mode", "<ret>").as_deref(),
            Some("org-table-return")
        );
        assert_eq!(
            bound("org-frozen-mode", "<ret>").as_deref(),
            Some("org-open-at-point"),
            "a printed page follows a link; it does not edit a table cell"
        );
    }

    lisp.eval("(org-mode)".into());
    wait(&shared, "org-mode after a reload", |ed| {
        (ed.settings.line_overflow == LineOverflow::Wrap && ed.settings.relative_line_numbers)
            .then_some(())
    });
    lisp.eval("(rust-mode)".into());
    wait(&shared, "rust-mode after a reload", |ed| {
        (ed.buffer.major_mode == "rust-mode"
            && ed.settings.line_overflow == LineOverflow::Truncate
            && ed.settings.relative_line_numbers)
            .then_some(())
    });
    assert_eq!(
        count(&shared, "left org-mode"),
        3,
        "the exit hook must survive the reload too; got {:#?}",
        last_messages(&shared, 12)
    );

    // --- the gutter follows the buffer's mode -------------------------------
    //
    // Last in the file on purpose. This changes major mode, and two assertions
    // above are statements about *how many* mode changes happened and about
    // which mode the buffer was left in — so anywhere earlier and it would be
    // measuring itself into someone else's test.
    //
    // The shipped config has just been reloaded, so the real
    // `set-no-gutter-modes` list is in effect rather than the one this test set.
    lisp.eval("(org-mode)".into());
    wait(&shared, "org to lose its gutter on entry", |ed| {
        (ed.buffer.line_numbers == Some(false)).then_some(())
    });
    lisp.eval("(rust-mode)".into());
    wait(&shared, "a mode off the list to get one", |ed| {
        (ed.buffer.line_numbers == Some(true)).then_some(())
    });
    // The editor-wide flag never moved: this is a per-buffer decision, which is
    // the entire reason it exists.
    assert!(shared.lock().unwrap().settings.line_numbers);

    // --- the settings follow the buffer on screen, not the last mode entered -
    //
    // The one check that fails if `buffer-switch-hook` regresses, driven exactly
    // as the bug was reported: open an org file, open a rust one, switch back.
    // The third step is the whole of it — before the hook existed it read
    // `(org-mode truncate 0)`, the mode right and the settings the *rust*
    // buffer's, so one visit to a code file cost every prose buffer its wrapping
    // and its measure for the rest of the session.
    //
    // Nothing here enters a mode. Both buffers have been in theirs since they
    // were loaded, so `%enter-major-mode` cannot be what puts the claims back
    // and only a report of the *switch* can — which is why the assertion is
    // meaningful rather than a restatement of the entry test above.
    //
    // Last in the file for the reason the block above is: it leaves two more
    // buffers open and changes major mode twice, and two assertions earlier are
    // counts of how many mode changes happened.
    let org = {
        let mut ed = shared.lock().unwrap();
        ed.load(
            "* notes\n",
            Some(PathBuf::from("/tmp/zemacs_test_modes_a.org")),
            Some("org".into()),
        );
        ed.buffer.id
    };
    wait(&shared, "the org buffer's own settings", |ed| {
        (ed.buffer.major_mode == "org-mode"
            && ed.settings.line_overflow == LineOverflow::Wrap
            && ed.settings.text_width == 80)
            .then_some(())
    });
    shared.lock().unwrap().load(
        "fn main() {}\n",
        Some(PathBuf::from("/tmp/zemacs_test_modes_b.rs")),
        Some("rust".into()),
    );
    wait(&shared, "the rust buffer's own settings", |ed| {
        (ed.buffer.major_mode == "rust-mode"
            && ed.settings.line_overflow == LineOverflow::Truncate
            && ed.settings.text_width == 0)
            .then_some(())
    });
    shared.lock().unwrap().switch_buffer_id(org);
    wait(&shared, "org's claims to come back with its buffer", |ed| {
        (ed.buffer.major_mode == "org-mode"
            && ed.settings.line_overflow == LineOverflow::Wrap
            && ed.settings.text_width == 80)
            .then_some(())
    });

    // --- ...and a buffer that is *not* on screen keeps its own wrapping ------
    //
    // The half above is about the editor's settings following the focus, and it
    // is only half the story: a second frame — or the other pane of a split —
    // goes on drawing the buffer you left, and `line_overflow` is one setting
    // for the whole editor. So clicking into a code frame reflowed the prose in
    // the frame beside it, which is what "switching to another frame turns off
    // visual-line mode" looks like from the outside.
    //
    // `Buffer::line_overflow` is the stamp that fixes it, and this asserts the
    // stamp rather than a pixel: the renderer reads it through
    // `zemacs_core::wraps`, which is the one statement anywhere of what a buffer
    // wraps at.
    shared.lock().unwrap().load(
        "fn other() {}\n",
        Some(PathBuf::from("/tmp/zemacs_test_modes_c.rs")),
        Some("rust".into()),
    );
    wait(&shared, "the code buffer to take the editor's settings", |ed| {
        (ed.buffer.major_mode == "rust-mode"
            && ed.settings.line_overflow == LineOverflow::Truncate)
            .then_some(())
    });
    {
        let ed = shared.lock().unwrap();
        let parked = ed.buffers().find(|b| b.id == org).expect("the org buffer is still open");
        assert_eq!(
            parked.line_overflow,
            Some(LineOverflow::Wrap),
            "the org buffer a second pane is still showing must stay wrapped",
        );
        assert_eq!(ed.buffer.line_overflow, Some(LineOverflow::Truncate));
        // `wraps` is what the renderer and `j` both ask, and it must disagree
        // about the two buffers even though there is one `Settings` behind them.
        assert!(zemacs_core::wraps(parked, &ed.settings));
        assert!(!zemacs_core::wraps(&ed.buffer, &ed.settings));
    }
}

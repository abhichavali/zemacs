//! The key path: the terminal layer, user and mode keymaps and their
//! prefixes, major and minor modes, the dired, magit and dashboard layers.

use super::*;

/// In a terminal the shell owns the keyboard. Every one of these would
/// otherwise be an editor command, and `d` deleting a word instead of
/// reaching the shell is the whole bug this guards.
#[test]
fn terminal_mode_hands_keys_to_the_shell() {
    let mut ed = fresh("");
    ed.apply(EditorCommand::SetMode(Mode::Terminal));
    for key in [
        Key::Char('d'),
        Key::Char('j'),
        Key::Char(':'),
        Key::Esc,
        Key::Enter,
        // C-c above all: reaching the editor instead would mean never being
        // able to interrupt a running program.
        Key::Ctrl('c'),
    ] {
        assert_eq!(
            ed.handle_key(key),
            vec![EditorCommand::TermKey(key)],
            "{key:?} must go to the shell"
        );
    }
    assert_eq!(ed.mode, Mode::Terminal, "and none of them leaves the mode");
}

/// The block above the arrows, which used to be dropped on the floor in
/// every mode: `key_from_keydown` had no arm for any of them, so they all
/// reached `combo_char` and answered `None`.
#[test]
fn the_navigation_block_moves_scrolls_and_deletes() {
    // Home is the line start and not the first non-blank — `0`, not `^`.
    let mut ed = fresh("    indented\n");
    feed(&mut ed, &keys("$"));
    feed(&mut ed, &[Key::Home]);
    assert_eq!(ed.buffer.cursor_line_col(), (0, 0));
    // The last *character*, not past it: `<end>` is `$`, and in Normal mode
    // the cursor cannot sit on the newline. Insert mode differs, and that
    // difference is `$`'s, not this key's.
    feed(&mut ed, &[Key::End]);
    assert_eq!(ed.buffer.cursor_line_col(), (0, 11));

    // Being motions rather than special cases, they take an operator. The
    // claim is that `d<end>` *is* `d$`, so it is asserted against `d$` and
    // is not also a second opinion about what `d$` ought to do.
    let mut ed = fresh("hello world\n");
    feed(&mut ed, &keys("wd"));
    feed(&mut ed, &[Key::End]);
    let mut same = fresh("hello world\n");
    feed(&mut same, &keys("wd$"));
    assert_eq!(ed.buffer.text.to_string(), same.buffer.text.to_string());

    // `⌦` is `x`, in Normal and over a selection both.
    let mut ed = fresh("abc\n");
    feed(&mut ed, &[Key::Delete]);
    assert_eq!(ed.buffer.text.to_string(), "bc\n");
    feed(&mut ed, &keys("vl"));
    feed(&mut ed, &[Key::Delete]);
    assert_eq!(ed.buffer.text.to_string(), "\n");

    // The page keys are `C-f`/`C-b`, which this asserts by running the same
    // check `join_paste_and_scroll_take_their_counts` makes of those.
    let mut ed = fresh("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n");
    ed.view.viewport_lines = 4;
    feed(&mut ed, &[Key::PageDown]);
    assert_eq!(ed.buffer.cursor_line_col(), (2, 0));
    feed(&mut ed, &[Key::PageUp]);
    assert_eq!(ed.buffer.cursor_line_col(), (0, 0));

    // An F-key does nothing at all until something binds it, in Normal and
    // in Insert — which is the whole of its default behaviour.
    let mut ed = fresh("abc\n");
    assert_eq!(ed.handle_key(Key::F(5)), vec![]);
    ed.apply(EditorCommand::SetMode(Mode::Insert));
    assert_eq!(ed.handle_key(Key::F(5)), vec![]);
    assert_eq!(ed.buffer.text.to_string(), "abc\n");
    // ...and once bound it fires, which is the only thing it is for.
    ed.apply(EditorCommand::BindKey {
        mode: "normal".into(),
        keys: "<f5>".into(),
        command: "my-f5".into(),
    });
    ed.apply(EditorCommand::SetMode(Mode::Normal));
    let out = ed.handle_key(Key::F(5));
    assert!(
        out.iter()
            .any(|c| matches!(c, EditorCommand::CallLisp(s) if s.contains("my-f5"))),
        "an F-key is a key a config can bind: {out:?}"
    );
}

/// `C-g` unwinds like `Esc` until a config binds it — the shipped one binds it
/// to `search-project` — and then it is that binding's, except while there is
/// something half-typed, where cancelling is still what it is pressed for.
#[test]
fn a_bound_c_g_runs_its_binding_and_still_cancels_a_pending_operator() {
    let mut ed = fresh("abc\n");
    ed.apply(EditorCommand::BindKey {
        mode: "normal".into(),
        keys: "C-g".into(),
        command: "my-search".into(),
    });
    let ran = |out: &[EditorCommand]| {
        out.iter().any(|c| matches!(c, EditorCommand::CallLisp(s) if s.contains("my-search")))
    };
    let out = ed.handle_key(Key::Ctrl('g'));
    assert!(ran(&out), "a bound C-g is its binding: {out:?}");
    ed.handle_key(Key::Char('d'));
    let out = ed.handle_key(Key::Ctrl('g'));
    assert!(!ran(&out), "mid-operator it cancels: {out:?}");
    // ...and the operator is gone: `w` now moves instead of deleting a word.
    ed.handle_key(Key::Char('w'));
    assert_eq!(ed.buffer.text.to_string(), "abc\n");
}

/// A config that bound `c` whole, then a runtime that binds `c a`: the
/// later binding has to win, or `c a` is a sequence nobody can type — the
/// lookup resolves an exact match before it asks about prefixes. And the
/// other way round, because both are what Emacs does and a family the
/// user has just overwritten with a whole key is not theirs any more.
#[test]
fn a_later_binding_displaces_a_prefix_or_a_family_in_the_same_map() {
    let bind = |ed: &mut Editor, keys: &str, command: &str| {
        ed.apply(EditorCommand::BindKey {
            mode: "magit".into(),
            keys: keys.into(),
            command: command.into(),
        })
    };
    let mut ed = fresh("x\n");
    ed.mode = Mode::Magit;
    bind(&mut ed, "c", "magit-refresh");
    bind(&mut ed, "c a", "magit-stage");
    bind(&mut ed, "c c", "magit-refresh");
    // `c` alone now waits for the rest, instead of running on the spot.
    let out = ed.handle_key(Key::Char('c'));
    assert!(
        out.iter().all(|c| !matches!(c, EditorCommand::Git(_))),
        "`c` is a prefix now: {out:?}"
    );
    let out = ed.handle_key(Key::Char('a'));
    assert_eq!(out, vec![EditorCommand::Git("stage".into())]);
    assert!(!ed.keymap.contains_key(&(Mode::Magit, "c".to_string())));

    // The family goes the moment `c` is asked for whole again.
    bind(&mut ed, "c", "magit-refresh");
    assert!(!ed.keymap.contains_key(&(Mode::Magit, "c a".to_string())));
    assert!(!ed.keymap.contains_key(&(Mode::Magit, "c c".to_string())));
    assert_eq!(
        ed.handle_key(Key::Char('c')),
        vec![EditorCommand::Git("refresh".into())]
    );
    // Another map's `c` family is nobody's business here.
    ed.apply(EditorCommand::BindKey {
        mode: "normal".into(),
        keys: "c x".into(),
        command: "elsewhere".into(),
    });
    bind(&mut ed, "c", "magit-refresh");
    assert!(ed.keymap.contains_key(&(Mode::Normal, "c x".to_string())));

    // Insert is the exception in one direction: `C-c` evaluates while you
    // type, and the `C-c d` that `define-key-everywhere` lands in this map
    // afterwards must not turn it into a key that waits.
    let insert = |ed: &mut Editor, keys: &str| {
        ed.apply(EditorCommand::BindKey {
            mode: "insert".into(),
            keys: keys.into(),
            command: "x".into(),
        })
    };
    insert(&mut ed, "C-c");
    insert(&mut ed, "C-c d");
    assert!(ed.keymap.contains_key(&(Mode::Insert, "C-c".to_string())));
    // ...while a whole key asked for afterwards still takes the family.
    insert(&mut ed, "C-x C-s");
    insert(&mut ed, "C-x");
    assert!(!ed.keymap.contains_key(&(Mode::Insert, "C-x C-s".to_string())));
}

/// Insert mode agrees with Normal about what they mean, so pressing `i`
/// does not change where Home lands.
#[test]
fn the_navigation_block_works_in_insert_too() {
    let mut ed = fresh("    indented\n");
    ed.apply(EditorCommand::SetMode(Mode::Insert));
    feed(&mut ed, &[Key::End]);
    assert_eq!(ed.buffer.cursor_line_col(), (0, 12));
    feed(&mut ed, &[Key::Home]);
    assert_eq!(ed.buffer.cursor_line_col(), (0, 0));
    // Forward delete, as against `<bs>`'s backward one.
    feed(&mut ed, &[Key::Delete]);
    assert_eq!(ed.buffer.text.to_string(), "   indented\n");
}

/// Every one of them belongs to the child. Home and End are readline's
/// line-start and line-end, the page keys move a full-screen program and
/// `⌦` is forward-delete — none of which the editor has any claim on while
/// a shell has the keyboard.
#[test]
fn the_navigation_block_reaches_the_shell() {
    let mut ed = fresh("");
    ed.apply(EditorCommand::SetMode(Mode::Terminal));
    for key in [
        Key::Home,
        Key::End,
        Key::PageUp,
        Key::PageDown,
        Key::Delete,
        Key::F(1),
        Key::F(12),
    ] {
        assert_eq!(
            ed.handle_key(key),
            vec![EditorCommand::TermKey(key)],
            "{key:?} must go to the shell"
        );
    }
}

/// ...but there has to be a way out, and it comes from the Terminal keymap
/// so `init.lisp` chooses it.
#[test]
fn the_terminal_keymap_is_the_way_out() {
    let mut ed = fresh("");
    ed.apply(EditorCommand::BindKey {
        mode: "terminal".into(),
        keys: "C-M-t".into(),
        command: "terminal-normal".into(),
    });
    ed.apply(EditorCommand::SetMode(Mode::Terminal));
    // The app does the mode change, because stepping out means loading the
    // scrollback into the buffer and core has no scrollback to load.
    assert_eq!(
        ed.handle_key(Key::CtrlMeta('t')),
        vec![EditorCommand::Term("normal".into())]
    );

    // A *Ctrl* binding from another mode must not be consulted here — that
    // is what stops a global `C-c` stealing SIGINT from the shell.
    ed.apply(EditorCommand::BindKey {
        mode: "normal".into(),
        keys: "C-c".into(),
        command: "eval-dwim".into(),
    });
    assert_eq!(
        ed.handle_key(Key::Ctrl('c')),
        vec![EditorCommand::TermKey(Key::Ctrl('c'))]
    );
}

/// ...and a binding made for the buffer's *mode* fires, which is what
/// `(define-key "ai-mode" "C-M-r" ...)` used to do silently nothing.
#[test]
fn a_mode_binding_fires_inside_a_terminal() {
    let mut ed = fresh("");
    ed.apply(EditorCommand::SetMajorMode("ai-mode".into()));
    ed.apply(EditorCommand::BindKey {
        mode: "ai-mode".into(),
        keys: "C-M-r".into(),
        command: "ai-restart".into(),
    });
    // Bound in both maps, so this also pins the order: the mode's map is
    // the narrower one and wins, exactly as it does in `normal_key`.
    ed.apply(EditorCommand::BindKey {
        mode: "terminal".into(),
        keys: "C-M-r".into(),
        command: "terminal-normal".into(),
    });
    ed.apply(EditorCommand::SetMode(Mode::Terminal));
    assert_eq!(
        ed.handle_key(Key::CtrlMeta('r')),
        vec![EditorCommand::CallLisp("(ai-restart)".into())]
    );

    // And the lookup reaches for nothing it was not given: `ai-mode` binds
    // no `C-c`, so SIGINT still leaves for the child.
    assert_eq!(
        ed.handle_key(Key::Ctrl('c')),
        vec![EditorCommand::TermKey(Key::Ctrl('c'))]
    );
}

/// ...and so does a *sequence* bound for it, at the price of holding its prefix
/// back until the next key says what it was.
#[test]
fn a_sequence_bound_for_the_mode_fires_inside_a_terminal_and_a_miss_is_typed() {
    let mut ed = fresh("");
    ed.apply(EditorCommand::SetMajorMode("ai-mode".into()));
    ed.apply(EditorCommand::BindKey {
        mode: "ai-mode".into(),
        keys: "C-c d".into(),
        command: "terminal-normal".into(),
    });
    // The same sequence in Normal is not this session's business.
    ed.apply(EditorCommand::BindKey {
        mode: "normal".into(),
        keys: "C-x d".into(),
        command: "terminal-normal".into(),
    });
    ed.apply(EditorCommand::SetMode(Mode::Terminal));

    assert_eq!(ed.handle_key(Key::Ctrl('c')), vec![]);
    assert_eq!(
        ed.handle_key(Key::Char('d')),
        vec![EditorCommand::Term("normal".into())]
    );

    // Not the sequence after all: both keys leave for the child, in order.
    assert_eq!(ed.handle_key(Key::Ctrl('c')), vec![]);
    assert_eq!(
        ed.handle_key(Key::Ctrl('c')),
        vec![
            EditorCommand::TermKey(Key::Ctrl('c')),
            EditorCommand::TermKey(Key::Ctrl('c'))
        ]
    );
    assert_eq!(
        ed.handle_key(Key::Ctrl('x')),
        vec![EditorCommand::TermKey(Key::Ctrl('x'))]
    );
}

/// ...but a Command-based binding *is*, so the editor stays reachable from
/// inside a shell. This is the difference between the two halves of the
/// policy, and the reason it is Command and not Ctrl.
#[test]
fn command_keys_fall_through_to_the_normal_keymap_in_a_terminal() {
    let mut ed = fresh("");
    for (keys, command) in [("M-x", "execute-command"), ("C-M-j", "switch-buffer")] {
        ed.apply(EditorCommand::BindKey {
            mode: "normal".into(),
            keys: keys.into(),
            command: command.into(),
        });
    }
    ed.apply(EditorCommand::SetMode(Mode::Terminal));

    // `M-x` opens its prompt rather than typing an `x` at the shell.
    ed.handle_key(Key::Meta('x'));
    assert!(ed.prompt.is_some(), "M-x must still work inside a terminal");
    ed.apply(EditorCommand::SetMode(Mode::Terminal));
    ed.prompt = None;

    ed.handle_key(Key::CtrlMeta('j'));
    assert!(
        ed.prompt.is_some(),
        "C-M-j must reach the buffer switcher, not the shell"
    );
    ed.prompt = None;

    // The plain keys are untouched by all of this: they still type.
    ed.apply(EditorCommand::SetMode(Mode::Terminal));
    assert_eq!(
        ed.handle_key(Key::Char('x')),
        vec![EditorCommand::TermKey(Key::Char('x'))]
    );
}

#[test]
fn a_terminal_buffer_is_read_only_and_named() {
    let mut ed = fresh("");
    ed.show_special(BufferKind::Terminal, "$ ls\n");
    assert_eq!(ed.buffer.name(), "*terminal*");
    assert!(ed.buffer.kind.is_generated());
    assert_eq!(ed.mode, Mode::Terminal);
    // Typing at it does not edit the flattened grid: the shell owns what is
    // on screen, and an edit would be silently overwritten next frame.
    ed.apply(EditorCommand::InsertText("nope".into()));
    assert_eq!(ed.buffer.text.to_string(), "$ ls\n");
}

/// The shipped config's `C-c r` — the binding TODO.org asked for and that
/// was impossible until a mode-local prefix started outranking a global
/// exact binding. Written against the real pair of bindings, because what
/// makes it work is precisely that they collide.
#[test]
fn org_c_c_r_previews_rather_than_evaluating() {
    let mut ed = fresh("(the-line)");
    ed.apply(EditorCommand::BindKey {
        mode: "normal".into(),
        keys: "C-c".into(),
        command: "eval-dwim".into(),
    });
    ed.apply(EditorCommand::BindKey {
        mode: "org-mode".into(),
        keys: "C-c r".into(),
        command: "org-latex-preview".into(),
    });

    // Not an org buffer: `C-c` is still whole, and still evaluates — which
    // it does by handing the *line* to Lisp, so that is what to look for.
    let cmds = ed.handle_key(Key::Ctrl('c'));
    assert!(
        cmds.iter()
            .any(|c| matches!(c, EditorCommand::CallLisp(s) if s.contains("(the-line)"))),
        "C-c outside org-mode must still evaluate the line, got {cmds:#?}"
    );

    ed.buffer.major_mode = "org-mode".into();
    // Now `C-c` is a prefix and must *not* fire the global binding. The one
    // thing it may emit is which-key's own report that a prefix is pending.
    let cmds = ed.handle_key(Key::Ctrl('c'));
    assert!(
        !cmds
            .iter()
            .any(|c| matches!(c, EditorCommand::CallLisp(s) if s.contains("(the-line)"))),
        "C-c in org-mode must wait for the next key, got {cmds:#?}"
    );
    // ...and the sequence completes to the org command.
    let cmds = ed.handle_key(Key::Char('r'));
    assert!(
        cmds.iter()
            .any(|c| matches!(c, EditorCommand::CallLisp(s) if s.contains("org-latex-preview"))),
        "C-c r in org-mode must preview, got {cmds:#?}"
    );
}

/// A listing is a buffer you browse, not a room with the door shut: the
/// leader key, `M-x` and the window verbs all have to survive it.
#[test]
fn normal_bindings_reach_dired_magit_and_the_dashboard() {
    for mode in [Mode::Dired, Mode::Magit, Mode::Dashboard] {
        let mut ed = fresh("a\nb\nc\n");
        ed.apply(EditorCommand::BindKey {
            mode: "normal".into(),
            keys: "M-x".into(),
            command: "execute-command".into(),
        });
        ed.apply(EditorCommand::BindKey {
            mode: "normal".into(),
            keys: "SPC f f".into(),
            command: "find-file".into(),
        });
        ed.apply(EditorCommand::SetMode(mode));

        // `execute-command` puts the picker up rather than answering with
        // a command, so the prompt is what "it fired" looks like.
        ed.handle_key(Key::Meta('x'));
        assert!(
            matches!(&ed.prompt, Some(p) if p.kind == PromptKind::Command),
            "M-x must open the command picker in {mode:?}"
        );
        ed.handle_key(Key::Esc);

        // And a *sequence*, which needs the prefix scan to look in the
        // Normal keymap too rather than giving up after `SPC`.
        for key in [Key::Char(' '), Key::Char('f')] {
            assert!(
                ed.handle_key(key).iter().all(|c| matches!(
                    c,
                    EditorCommand::CallLisp(s) if s.contains("which-key")
                )),
                "{mode:?} must still be waiting mid-sequence"
            );
        }
        ed.handle_key(Key::Char('f'));
        assert!(
            matches!(&ed.prompt, Some(p) if p.kind == PromptKind::File),
            "SPC f f must complete in {mode:?}"
        );
    }
}

/// `+` is a *shifted* key and a vim motion both, so the two ways a dired
/// binding on it could quietly stop working are the ones worth pinning: a
/// keymap lookup that never sees the `+` the keyboard makes out of `⇧=`,
/// and a grammar arm claiming it before the user's binding is consulted.
#[test]
fn a_shifted_punctuation_binding_reaches_dired() {
    let mut ed = fresh("a\nb\n");
    ed.apply(EditorCommand::BindKey {
        mode: "dired".into(),
        keys: "+".into(),
        command: "dired-mkdir".into(),
    });
    ed.apply(EditorCommand::SetMode(Mode::Dired));
    assert_eq!(
        ed.handle_key(Key::Char('+')),
        vec![EditorCommand::Dired("mkdir".into())]
    );
}

#[test]
fn user_keymap_beats_builtin() {
    // `d` alone is the delete operator; bound, it must reach Lisp instead.
    let mut ed = fresh("abc");
    let out = bind_and_press(&mut ed, "d", "my-command");
    assert_eq!(out, vec![EditorCommand::CallLisp("(my-command)".into())]);
    assert_eq!(ed.buffer.text.to_string(), "abc");
}

#[test]
fn a_bound_key_resolves_builtin_verbs_too() {
    // Binding to `find-file` must open the prompt, not call a Lisp function
    // of that name — the primitive wants a path and cannot ask for one.
    let mut ed = fresh("abc");
    let out = bind_and_press(&mut ed, "SPC f f", "find-file");
    assert!(!out.iter().any(|c| matches!(c, EditorCommand::CallLisp(_))));
    assert_eq!(
        ed.prompt.as_ref().map(|p| p.kind),
        Some(crate::PromptKind::File)
    );

    let mut ed = fresh("abc");
    assert!(bind_and_press(&mut ed, "SPC q q", "quit").contains(&EditorCommand::Quit));
}

/// The signal the draw loop skips frames on. What makes it usable is that it
/// is *conservative*: everything that could have changed the screen moves
/// it, including the things that changed nothing.
#[test]
fn every_keystroke_and_every_command_moves_the_generation() {
    let mut ed = fresh("hello\n");
    let mut seen = ed.generation;
    macro_rules! moved {
        ($what:expr) => {
            assert_ne!(ed.generation, seen, "{} left the generation still", $what);
            seen = ed.generation;
        };
    }

    ed.handle_key(Key::Char('l'));
    moved!("a motion");
    // A key that does nothing at all — `k` on the first line — still costs a
    // frame rather than risking one that should have happened.
    ed.handle_key(Key::Char('k'));
    moved!("a motion that could not move");
    ed.apply(EditorCommand::InsertChar('x'));
    moved!("an edit");
    // A command that was *refused* wrote to the status line, so it changed
    // the screen and has to say so. This is the case a bump placed after the
    // read-only guard would miss.
    ed.show_special(crate::BufferKind::Dired, "listing");
    ed.apply(EditorCommand::InsertChar('x'));
    moved!("an edit a read-only buffer refused");
    // ...and a plain message, which reaches no other counter in the editor.
    ed.apply(EditorCommand::Message("hello".into()));
    moved!("a message");
    let _ = seen;
}

#[test]
fn insert_and_dashboard_bindings_fire() {
    let mut ed = fresh("abc");
    ed.apply(EditorCommand::BindKey {
        mode: "insert".into(),
        keys: "M-+".into(),
        command: "text-scale-increase".into(),
    });
    feed(&mut ed, &keys("i"));
    assert_eq!(ed.mode, Mode::Insert);
    let out = ed.handle_key(Key::Meta('+'));
    assert_eq!(
        out,
        vec![EditorCommand::CallLisp("(text-scale-increase)".into())]
    );
    // and typing still inserts
    assert_eq!(ed.handle_key(Key::Char('z')), vec![EditorCommand::InsertChar('z')]);

    let mut ed = Editor::new();
    ed.apply(EditorCommand::BindKey {
        mode: "dashboard".into(),
        keys: "z".into(),
        command: "lisp-version".into(),
    });
    assert_eq!(
        ed.handle_key(Key::Char('z')),
        vec![EditorCommand::CallLisp("(lisp-version)".into())]
    );
}

#[test]
fn meta_keys_tokenize_as_emacs_writes_them() {
    assert_eq!(Key::Meta('+').token(), "M-+");
    assert_eq!(Key::Meta('-').token(), "M--");
    assert_eq!(normalize_keys("M-+"), "M-+");
    assert_eq!(normalize_keys("M--"), "M--");
}

#[test]
fn c_c_finishes_a_commit_message_but_still_evaluates_elsewhere() {
    let mut ed = fresh("(+ 1 2)");
    // ordinary buffer: C-c evaluates
    assert!(matches!(
        ed.run_action("eval-dwim").as_slice(),
        [EditorCommand::CallLisp(_)]
    ));

    // commit message: the same key finishes the commit instead
    ed.show_special(crate::BufferKind::CommitMessage, "\n# comment\n");
    assert_eq!(
        ed.run_action("eval-dwim"),
        vec![EditorCommand::Git("commit-finish".into())]
    );
    assert_eq!(ed.buffer.name(), "COMMIT_EDITMSG");
    // and it is an ordinary editable buffer, not a mode of its own
    assert_eq!(ed.mode, Mode::Normal);
    feed(&mut ed, &[Key::Char('i'), Key::Char('h'), Key::Char('i')]);
    assert!(ed.buffer.text.to_string().starts_with("hi"));
}

#[test]
fn a_buffer_gets_a_major_mode_from_its_file_and_fires_the_hook() {
    let mut ed = fresh("");
    assert_eq!(ed.buffer.major_mode, crate::FUNDAMENTAL);

    ed.pending_hooks.clear();
    ed.load("* Heading\n", Some("/tmp/notes.org".into()), Some("org".into()));
    assert_eq!(ed.buffer.major_mode, "org-mode");
    assert!(ed.pending_hooks.contains(&"org-mode-hook".to_string()));

    // and a file with no known language falls back rather than guessing
    ed.load("plain\n", Some("/tmp/x.unknown".into()), None);
    assert_eq!(ed.buffer.major_mode, crate::FUNDAMENTAL);
}

#[test]
fn a_major_mode_binding_only_applies_in_that_mode() {
    let mut ed = fresh("hello world");
    ed.apply(EditorCommand::BindKey {
        mode: "org-mode".into(),
        keys: "<tab>".into(),
        command: "org-cycle".into(),
    });
    // not an org buffer: Tab is not hijacked
    assert!(!ed
        .handle_key(Key::Tab)
        .contains(&EditorCommand::CallLisp("(org-cycle)".into())));

    ed.load("* h\n", Some("/tmp/a.org".into()), Some("org".into()));
    assert_eq!(
        ed.handle_key(Key::Tab),
        vec![EditorCommand::CallLisp("(org-cycle)".into())]
    );
}

#[test]
fn a_minor_mode_overrides_the_major_one() {
    let mut ed = fresh("x");
    ed.apply(EditorCommand::SetMajorMode("org-mode".into()));
    for (mode, cmd) in [("org-mode", "org-thing"), ("my-minor", "minor-thing")] {
        ed.apply(EditorCommand::BindKey {
            mode: mode.into(),
            keys: "g z".into(),
            command: cmd.into(),
        });
    }
    let press = |ed: &mut Editor| {
        ed.handle_key(Key::Char('g'));
        ed.handle_key(Key::Char('z'))
    };
    assert_eq!(
        press(&mut ed),
        vec![EditorCommand::CallLisp("(org-thing)".into())]
    );

    ed.apply(EditorCommand::SetMinorMode("my-minor".into(), true));
    assert_eq!(
        press(&mut ed),
        vec![EditorCommand::CallLisp("(minor-thing)".into())]
    );
    // ...and switching it off hands the key back
    ed.apply(EditorCommand::SetMinorMode("my-minor".into(), false));
    assert_eq!(
        press(&mut ed),
        vec![EditorCommand::CallLisp("(org-thing)".into())]
    );
}

/// A minor-mode binding answers in Visual too, which is the whole reason
/// magit's `s` and `u` live in one.
///
/// A *state* keymap layers over Normal only, so pressing `V` to select the
/// lines you mean to stage is exactly the moment magit stops answering. The
/// fix is a minor mode on the status buffer rather than a change to how
/// state keymaps layer — because `k` is bound to discard, and a listing
/// keymap reaching Visual would turn the key that *builds* the selection
/// into the key that throws the work away.
#[test]
fn a_minor_mode_binding_answers_in_visual_mode_as_well_as_normal() {
    let mut ed = fresh("one\ntwo\nthree");
    ed.apply(EditorCommand::SetMinorMode("magit-mode".into(), true));
    ed.apply(EditorCommand::BindKey {
        mode: "magit-mode".into(),
        keys: "s".into(),
        command: "magit-stage".into(),
    });
    assert_eq!(
        ed.handle_key(Key::Char('s')),
        vec![EditorCommand::Git("stage".into())],
        "in Normal"
    );

    feed(&mut ed, &keys("V"));
    assert!(ed.mode.is_visual());
    assert_eq!(
        ed.handle_key(Key::Char('s')),
        vec![EditorCommand::Git("stage".into())],
        "and over a selection, which is the case that was unreachable"
    );

    // ...and `j`/`k` are still motions in there, which is what makes a
    // selection possible at all. Bind `k` in this map and staging a region
    // becomes impossible *by discarding it*.
    let before = ed.buffer.cursor_line_col().0;
    feed(&mut ed, &keys("j"));
    assert_eq!(ed.buffer.cursor_line_col().0, before + 1);
    feed(&mut ed, &keys("k"));
    assert_eq!(ed.buffer.cursor_line_col().0, before);
}

#[test]
fn m_x_org_mode_sets_the_major_mode() {
    let mut ed = fresh("x");
    assert_eq!(
        ed.run_action("org-mode"),
        vec![EditorCommand::SetMajorMode("org-mode".into())]
    );
    // but a Lisp command whose name ends in -mode still reaches Lisp
    ed.commands = vec!["my-cute-mode".into()];
    assert_eq!(
        ed.run_action("my-cute-mode"),
        vec![EditorCommand::CallLisp("(my-cute-mode)".into())]
    );
}

#[test]
fn dashboard_hotkey_runs_lisp() {
    let mut ed = Editor::new();
    ed.apply(EditorCommand::AddDashboardItem {
        key: 'p',
        label: "Projects".into(),
        action: "zemacs-projects".into(),
        hint: String::new(),
    });
    let out = ed.handle_key(Key::Char('p'));
    assert!(out.contains(&EditorCommand::CallLisp("(zemacs-projects)".into())));
}

/// `C-w l` over the dashboard opened the row it was on, and `C-w j` moved down it.
#[test]
fn a_window_command_on_the_dashboard_is_not_one_of_its_items() {
    let mut ed = Editor::new();
    ed.apply(EditorCommand::ShowDashboard);
    assert_eq!(ed.mode, Mode::Dashboard);
    for (key, to) in [(Key::Char('l'), (1, 0)), (Key::Char('j'), (0, 1))] {
        ed.handle_key(Key::Ctrl('w'));
        assert_eq!(ed.handle_key(key), [EditorCommand::Arrange(frame::Arrange::Focus(to))]);
    }
}

/// The game in the theme's picture: `i` starts it, it has the plain keys while it
/// is on, and the ones with a modifier are still the editor's.
#[test]
fn a_game_on_the_dashboard_takes_the_plain_keys_until_escape() {
    let mut ed = Editor::new();
    ed.apply(EditorCommand::ShowDashboard);
    let start = EditorCommand::PlayTheme { on: true, frame: String::new() };
    // A theme with no game: `i` is what it always was here, and asking says so.
    assert!(!ed.handle_key(Key::Char('i')).contains(&start));
    ed.apply(EditorCommand::ShowDashboard);
    ed.apply(start.clone());
    assert!(!ed.playing() && ed.status.contains("no game"), "{}", ed.status);

    let (tagline, art) = crate::dashboard::parse_character("a duel\u{c}play 33\n", 90, true);
    ed.apply(EditorCommand::SetThemeCharacter { tagline, art });
    assert_eq!(ed.handle_key(Key::Char('i')), [start.clone()]);
    ed.apply(start.clone());
    assert!(ed.playing());

    // `q` quits and `j` moves the selection, and neither does either.
    let selected = ed.dashboard.selected;
    for key in [Key::Char('q'), Key::Char('j'), Key::Enter, Key::Left] {
        assert_eq!(ed.handle_key(key), []);
    }
    assert_eq!(ed.dashboard.selected, selected);
    let pressed = &ed.dashboard.art.as_ref().unwrap().play.as_ref().unwrap().pressed;
    assert_eq!(*pressed, [Key::Char('q'), Key::Char('j'), Key::Enter, Key::Left]);

    // `C-w l` is still a window command, both of its keys.
    ed.handle_key(Key::Ctrl('w'));
    assert_eq!(ed.handle_key(Key::Char('l')), [EditorCommand::Arrange(frame::Arrange::Focus((1, 0)))]);
    assert!(ed.playing());

    assert_eq!(ed.handle_key(Key::Esc), []);
    assert!(!ed.playing());
    assert_eq!(ed.mode, Mode::Dashboard, "out of the game, and not out of the dashboard");

    // A config's own `i` comes first.
    ed.apply(EditorCommand::AddDashboardItem {
        key: 'i',
        label: "Inbox".into(),
        action: "inbox".into(),
        hint: String::new(),
    });
    assert_eq!(ed.handle_key(Key::Char('i')), [EditorCommand::CallLisp("(inbox)".into())]);
}

#[test]
fn a_digit_a_keymap_has_claimed_is_its_command_and_counts_everywhere_else() {
    let mut ed = fresh("a\nb\nc\nd\ne\nf\ng\nh\n");
    ed.mode = Mode::Magit;
    ed.apply(EditorCommand::BindKey { mode: "magit".into(), keys: "2".into(), command: "level-two".into() });
    let cmds = ed.handle_key(Key::Char('2'));
    assert!(matches!(&cmds[..], [EditorCommand::CallLisp(f)] if f.contains("level-two")), "{cmds:?}");
    // One that is not bound begins a count, and any goes on with one.
    for c in "3j".chars() {
        for cmd in ed.handle_key(Key::Char(c)) {
            ed.apply(cmd);
        }
    }
    assert_eq!(ed.buffer.cursor_line_col().0, 3);
    ed.apply(EditorCommand::MoveTo(0));
    ed.handle_key(Key::Char('3'));
    assert!(ed.handle_key(Key::Char('2')).is_empty(), "the second digit of a count");
}

/// `C-h` turns which-key's page as it does in Emacs. It is no key of the sequence,
/// which goes on waiting, unless the keymap has it for one.
#[test]
fn c_h_turns_the_page_of_which_key_and_the_keys_go_on_waiting() {
    let bind = |ed: &mut Editor, keys: &str, command: &str| {
        ed.apply(EditorCommand::BindKey { mode: "normal".into(), keys: keys.into(), command: command.into() })
    };
    let open = |ed: &mut Editor| {
        ed.handle_key(Key::Char(' '));
        ed.apply(EditorCommand::WhichKey(Some("f my-f".into())));
    };
    let mut ed = fresh("abc\n");
    bind(&mut ed, "SPC f", "my-f");
    open(&mut ed);
    assert_eq!(ed.typed_keys(), "SPC");
    assert_eq!(ed.handle_key(Key::Ctrl('h')), vec![]);
    assert_eq!((ed.which_key_page, ed.typed_keys().as_str()), (1, "SPC"));
    let out = ed.handle_key(Key::Char('f'));
    assert!(out.iter().any(|c| matches!(c, EditorCommand::CallLisp(s) if s.contains("my-f"))), "{out:?}");
    assert_eq!((ed.which_key_page, ed.which_key.len()), (0, 0), "answered, so the panel and its page are gone");

    bind(&mut ed, "SPC C-h", "my-help");
    open(&mut ed);
    let out = ed.handle_key(Key::Ctrl('h'));
    assert!(out.iter().any(|c| matches!(c, EditorCommand::CallLisp(s) if s.contains("my-help"))), "{out:?}");
    assert_eq!(ed.which_key_page, 0);
}

//! `M-x` and the prompt line: completion, navigation, history, the buffer
//! switcher and its previews, `consult-line`, and a prompt Lisp opened.

use super::*;

#[test]
fn m_x_completes_and_calls_a_lisp_command() {
    let mut ed = fresh("abc");
    ed.commands = vec![
        "text-scale-increase".into(),
        "find-file".into(),
        "switch-buffer".into(),
    ];
    let out = bind_and_press(&mut ed, "M-x", "execute-command");
    assert!(out.is_empty());
    assert_eq!(ed.prompt.as_ref().map(|p| p.kind), Some(PromptKind::Command));

    // fuzzy-match down to one command, then run it
    feed(&mut ed, &keys("tsi"));
    assert_eq!(
        ed.prompt.as_ref().and_then(|p| p.current()),
        Some("text-scale-increase")
    );
    let out: Vec<_> = ed.handle_key(Key::Enter);
    assert_eq!(
        out,
        vec![EditorCommand::CallLisp("(text-scale-increase)".into())]
    );
    assert!(ed.prompt.is_none());
}

#[test]
fn m_x_offers_builtin_verbs_as_well_as_lisp_commands() {
    let mut ed = fresh("");
    ed.commands = vec!["reload-config".into()];
    ed.open_prompt(PromptKind::Command);
    let items = &ed.prompt.as_ref().unwrap().items;
    // built-in verbs are runnable by name without any Lisp defining them
    for verb in ["new-frame", "split-window-right", "eval-buffer", "quit"] {
        assert!(items.iter().any(|i| i == verb), "{verb} missing from M-x");
    }
    assert!(items.iter().any(|i| i == "reload-config"));

    feed(&mut ed, &keys("nfr"));
    assert_eq!(ed.prompt.as_ref().unwrap().current(), Some("new-frame"));
    for cmd in ed.handle_key(Key::Enter) {
        ed.apply(cmd);
    }
    assert_eq!(ed.frames.len(), 2);
}

#[test]
fn a_prompt_takes_a_paste_from_cmd_v_as_well_as_c_y() {
    for key in [Key::Meta('v'), Key::Ctrl('y')] {
        let mut ed = fresh("");
        ed.register = "sk-ant\nkey\n".into();
        ed.open_prompt(PromptKind::Command);
        feed(&mut ed, &keys("a"));
        ed.handle_key(key);
        // One line: the newline inside becomes a space and the one at the end goes.
        assert_eq!(ed.prompt.as_ref().unwrap().text, "ask-ant key", "{key:?}");
    }
}

#[test]
fn m_x_can_run_a_command_that_was_never_registered() {
    let mut ed = fresh("");
    ed.open_prompt(PromptKind::Command);
    feed(&mut ed, &keys("my-thing"));
    assert_eq!(
        ed.handle_key(Key::Enter),
        vec![EditorCommand::CallLisp("(my-thing)".into())]
    );
}

/// The comment over `BUILTIN_COMMANDS` asks a human to keep the list in
/// step with the match in `run_action`. This is that same request, made of
/// something that will actually notice: an offered name with no arm behind
/// it falls through to the Lisp fallback above, so `M-x` lists it and
/// running it reports an undefined function.
///
/// Only this direction is checkable and only this direction is a bug. The
/// match deliberately has arms the list leaves out — `M-x`, `consult-line`,
/// `goto-line`, `grep`, `term` and `shell` are second spellings of verbs
/// already offered, and `open:` takes an argument.
///
/// A fresh editor per name because these are real verbs: several open a
/// prompt, and one leaves ace labels up.
#[test]
fn every_offered_verb_has_an_arm_behind_it() {
    for name in crate::evil::BUILTIN_COMMANDS {
        let mut ed = fresh("hello\n");
        assert_ne!(
            ed.run_action(name),
            vec![EditorCommand::CallLisp(format!("({name})"))],
            "{name} is offered by M-x and `run_action` has no arm for it"
        );
    }
}

/// The other direction of the same list, for `project-` only: a name core
/// does not offer is Lisp's. `project-make` and `project-clone` are
/// `defun`s in `runtime/library.lisp`, and a bare prefix test turned both
/// into a verb the app has never heard of.
///
/// The rest came the same way and by hand: wave 2 moved `root`, `dired`,
/// `compile` and `test` into `runtime/plugins/project.lisp` and wave 3 moved
/// the four pickers, and the *only* thing that makes a Lisp `project-…`
/// reachable is its absence from `BUILTIN_COMMANDS`. Leaving one behind
/// would route the key to a verb `Project::run_verb` no longer has, which
/// reports "unknown project verb" — so this is the assertion that catches a
/// half-finished migration.
#[test]
fn a_project_name_core_does_not_own_reaches_lisp() {
    for name in [
        "project-make",
        "project-clone",
        "project-root",
        "project-dired",
        "project-compile",
        "project-test",
        "project-find-file",
        "project-find-dir",
        "project-switch",
        "project-open",
    ] {
        let mut ed = fresh("hello\n");
        assert_eq!(
            ed.run_action(name),
            vec![EditorCommand::CallLisp(format!("({name})"))],
            "{name} is Lisp's and was swallowed by the `project-` prefix"
        );
    }
    // ...and the one verb core still owns goes to the app. It is about the
    // *cache* rather than about projects, which is why it stayed.
    assert_eq!(
        fresh("hello\n").run_action("project-forget"),
        vec![EditorCommand::Project("forget".into())]
    );
}

/// The two halves of an annotated `M-x` row, which have to agree: the
/// candidate on screen carries a docstring and a key, and the command is
/// only its first word. Getting that wrong means `M-x` calls a Lisp
/// function whose name is the whole sentence, and the history recalls a
/// sentence you cannot press Enter on.
#[test]
fn an_annotated_row_runs_and_is_remembered_as_the_command_alone() {
    let mut ed = fresh("");
    // Exactly the shape `%annotated-command` builds: name, padding, the
    // first line of the docstring, then the key in parentheses.
    ed.commands = vec!["qzz-thing                Do the thing (SPC q z)".into()];
    ed.open_prompt(PromptKind::Command);
    feed(&mut ed, &keys("qzz"));
    assert_eq!(
        ed.handle_key(Key::Enter),
        vec![EditorCommand::CallLisp("(qzz-thing)".into())],
        "the annotation must not reach the image"
    );

    // ...and it comes back off `M-p` as something you could press Enter on.
    ed.open_prompt(PromptKind::Command);
    feed(&mut ed, &keys("xy"));
    ed.handle_key(Key::Meta('p'));
    assert_eq!(ed.prompt.as_ref().unwrap().text, "qzz-thing");
    // Walking forward off the end gives back what was being typed rather
    // than stranding you on the oldest entry.
    ed.handle_key(Key::Meta('n'));
    assert_eq!(ed.prompt.as_ref().unwrap().text, "xy");
    // A kind with nothing in it is simply a no-op, not a wrong recall.
    ed.open_prompt(PromptKind::File);
    ed.handle_key(Key::Meta('p'));
    assert_eq!(ed.prompt.as_ref().unwrap().text, "");
}

#[test]
fn prompt_navigation_accepts_both_spellings() {
    let mut ed = fresh("");
    // A prefix no built-in verb matches, so the list is just these three.
    ed.commands = vec!["qzz-aaa".into(), "qzz-bbb".into(), "qzz-ccc".into()];
    ed.open_prompt(PromptKind::Command);
    feed(&mut ed, &keys("qzz-"));
    assert_eq!(ed.prompt.as_ref().unwrap().matches.len(), 3);
    assert_eq!(ed.prompt.as_ref().unwrap().current(), Some("qzz-aaa"));

    for (key, want) in [
        (Key::Ctrl('j'), "qzz-bbb"),
        (Key::Ctrl('n'), "qzz-ccc"),
        (Key::Down, "qzz-aaa"),
        (Key::Ctrl('k'), "qzz-ccc"),
        (Key::Ctrl('p'), "qzz-bbb"),
        (Key::Up, "qzz-aaa"),
    ] {
        ed.handle_key(key);
        assert_eq!(
            ed.prompt.as_ref().unwrap().current(),
            Some(want),
            "after {key:?}"
        );
    }
}

#[test]
fn tab_completes_and_descends_directories() {
    let mut ed = fresh("");
    ed.open_prompt(PromptKind::File);
    // what the app would supply for the typed directory
    ed.prompt
        .as_mut()
        .unwrap()
        .set_items(vec!["src/core/".into(), "src/main.rs".into()]);

    ed.handle_key(Key::Tab);
    // the input became the directory, so the app will list *it* next
    assert_eq!(ed.prompt.as_ref().unwrap().text, "src/core/");

    // descending: new listing for that directory
    ed.prompt
        .as_mut()
        .unwrap()
        .set_items(vec!["src/core/lib.rs".into(), "src/core/evil.rs".into()]);
    ed.handle_key(Key::Tab);
    assert_eq!(ed.prompt.as_ref().unwrap().text, "src/core/lib.rs");

    // Tab again is stable: completing narrowed it to a single match, so
    // there is nothing to cycle to.
    ed.handle_key(Key::Tab);
    assert_eq!(ed.prompt.as_ref().unwrap().text, "src/core/lib.rs");
}

#[test]
fn tab_cycles_when_completing_leaves_several_matches() {
    let mut ed = fresh("");
    ed.open_prompt(PromptKind::File);
    ed.prompt
        .as_mut()
        .unwrap()
        .set_items(vec!["notes.md".into(), "notes.md.bak".into()]);

    ed.handle_key(Key::Tab);
    assert_eq!(ed.prompt.as_ref().unwrap().text, "notes.md");
    // both still match, so Tab moves to the next one
    ed.handle_key(Key::Tab);
    assert_eq!(ed.prompt.as_ref().unwrap().current(), Some("notes.md.bak"));
}

#[test]
fn m_x_works_on_the_dashboard() {
    // The mode the editor opens in — a binding missing here reads as M-x
    // being broken, because it is the first thing you would try.
    let mut ed = Editor::new();
    ed.apply(EditorCommand::BindKey {
        mode: "dashboard".into(),
        keys: "M-x".into(),
        command: "execute-command".into(),
    });
    ed.handle_key(Key::Meta('x'));
    assert_eq!(ed.prompt.as_ref().map(|p| p.kind), Some(PromptKind::Command));
}

/// `M-<bs>` in a prompt eats a word, and eats the separator before it on
/// the next press — the two-step that makes it usable for walking back up
/// a path. The last press, on an empty line, cancels like `<bs>` does.
#[test]
fn meta_backspace_kills_a_word_in_the_prompt() {
    let mut ed = fresh("");
    ed.run_action("find-file");
    feed(&mut ed, &keys("~/src/doc"));

    for want in ["~/src/", "~/", ""] {
        for cmd in ed.handle_key(Key::MetaBackspace) {
            ed.apply(cmd);
        }
        assert_eq!(ed.prompt.as_ref().map(|p| p.text.clone()).as_deref(), Some(want));
    }
    for cmd in ed.handle_key(Key::MetaBackspace) {
        ed.apply(cmd);
    }
    assert!(ed.prompt.is_none(), "empty prompt cancels, as `<bs>` does");
}

/// The switcher shows you the buffer you are pointing at, and cancelling
/// puts back the one you came from.
///
/// The trap this guards is that switching *reorders* the buffer list — the
/// outgoing buffer goes to the front, which is what makes the switcher
/// most-recently-used. So a preview built on the indices the candidates had
/// when the prompt opened would scramble them on the first arrow key, and
/// each subsequent press would show a buffer other than the highlighted one.
/// Hence ids, and hence this test moving the selection *twice*.
/// A name alone does not say what a buffer *is* — two `mod.rs` and a
/// `*scratch*` read alike. The mode is the missing word, and it is the one
/// the modeline already uses, so the switcher and the strip agree.
#[test]
fn the_buffer_switcher_names_the_mode() {
    let mut ed = fresh("first");
    ed.apply(EditorCommand::CreateBuffer("*second*".into()));
    ed.run_action("switch-buffer");
    let items = ed.prompt.as_ref().unwrap().items.clone();
    assert!(
        items.iter().all(|i| i.ends_with("Fundamental")),
        "every row should name its mode; got {items:#?}"
    );
    // Padded to one column, so the modes line up rather than tracking the
    // ragged right edge of the names.
    let widths: Vec<usize> = items
        .iter()
        .map(|i| i.rfind("Fundamental").unwrap())
        .collect();
    assert!(widths.windows(2).all(|w| w[0] == w[1]), "{items:#?}");
}

/// `C-x b RET` should go somewhere. The buffer you are looking at is not a
/// useful default for a command whose whole job is to leave it.
#[test]
fn the_switcher_opens_on_the_buffer_you_would_switch_to() {
    let mut ed = fresh("first");
    let home = ed.buffer.id;
    ed.apply(EditorCommand::CreateBuffer("*second*".into()));
    ed.apply(EditorCommand::CreateBuffer("*third*".into()));
    let third = ed.buffer.id;

    ed.run_action("switch-buffer");
    let p = ed.prompt.as_ref().unwrap();
    assert_ne!(p.ids[p.matches[p.selected]], third, "not the live buffer");
    assert!(p.current().unwrap().starts_with("*second*"), "the last one");
    // Still offered, though — moved to the back, not dropped, so the way
    // home is one `C-p` and the ids still name every row.
    assert_eq!(p.ids.last(), Some(&third), "{:?}", p.items);
    assert!(p.ids.contains(&home));

    // Enter takes it, without a keystroke in between.
    for cmd in ed.handle_key(Key::Enter) {
        ed.apply(cmd);
    }
    assert_eq!(ed.buffer.name(), "*second*");
}

/// The order is how recently each buffer was *used*, not how recently it
/// was picked here: a buffer reached by any other route still moves up.
#[test]
fn the_switcher_is_ordered_by_use_not_by_its_own_history() {
    let mut ed = fresh("first");
    let first = ed.buffer.id;
    ed.apply(EditorCommand::CreateBuffer("*second*".into()));
    let second = ed.buffer.id;
    ed.apply(EditorCommand::CreateBuffer("*third*".into()));
    let third = ed.buffer.id;

    // Pick `*second*` through the switcher, so it is in its history.
    ed.run_action("switch-buffer");
    for cmd in ed.handle_key(Key::Enter) {
        ed.apply(cmd);
    }
    assert_eq!(ed.buffer.id, second);

    // Then visit the others by some route that is not the switcher.
    ed.switch_buffer_id(first);
    ed.switch_buffer_id(third);

    ed.run_action("switch-buffer");
    let p = ed.prompt.as_ref().unwrap();
    let shown: Vec<BufferId> = p.matches.iter().map(|&i| p.ids[i]).collect();
    assert_eq!(&shown[..2], &[first, second], "{:?}", p.items);
    assert_eq!(shown.last(), Some(&third), "the live one goes last");
}

#[test]
fn the_buffer_switcher_shows_what_it_is_pointing_at() {
    let mut ed = fresh("first");
    ed.apply(EditorCommand::CreateBuffer("*second*".into()));
    ed.apply(EditorCommand::CreateBuffer("*third*".into()));
    let home = ed.buffer.id;

    ed.run_action("switch-buffer");
    assert_eq!(ed.prompt.as_ref().map(|p| p.kind), Some(PromptKind::Buffer));
    let names = ed.prompt.as_ref().unwrap().items.clone();
    let ids = ed.prompt.as_ref().unwrap().ids.clone();
    assert_eq!(names.len(), ids.len(), "one id per candidate");

    // Down twice. The second press is the one that would fail on indices:
    // by then the first preview has already moved the editor's own list.
    let mut seen = Vec::new();
    for _ in 0..2 {
        for cmd in ed.handle_key(Key::Ctrl('n')) {
            ed.apply(cmd);
        }
        let p = ed.prompt.as_ref().unwrap();
        let want = p.ids[p.matches[p.selected]];
        assert_eq!(ed.buffer.id, want, "the live buffer is the highlighted one");
        seen.push(want);
    }
    assert_ne!(seen[0], seen[1], "two presses, two different buffers");

    // Escape comes home — to the *buffer*, which is the thing a cursor
    // offset is meaningless without.
    for cmd in ed.handle_key(Key::Esc) {
        ed.apply(cmd);
    }
    assert!(ed.prompt.is_none());
    assert_eq!(ed.buffer.id, home, "cancelling restores the buffer");

    // ...and accepting lands on the highlighted one for good.
    ed.run_action("switch-buffer");
    for cmd in ed.handle_key(Key::Ctrl('n')) {
        ed.apply(cmd);
    }
    let want = {
        let p = ed.prompt.as_ref().unwrap();
        p.ids[p.matches[p.selected]]
    };
    for cmd in ed.handle_key(Key::Enter) {
        ed.apply(cmd);
    }
    assert!(ed.prompt.is_none());
    assert_eq!(ed.buffer.id, want);
}

#[test]
fn consult_line_previews_and_jumps() {
    let mut ed = fresh("alpha\nbeta\ngamma\ndelta");
    let start = ed.buffer.cursor;
    ed.run_action("search-line");
    assert_eq!(ed.prompt.as_ref().map(|p| p.kind), Some(PromptKind::Line));

    // narrowing moves the cursor to the candidate — consult's preview
    feed(&mut ed, &keys("gam"));
    assert_eq!(ed.buffer.cursor_line_col().0, 2);

    // Enter lands there for good
    for cmd in ed.handle_key(Key::Enter) {
        ed.apply(cmd);
    }
    assert!(ed.prompt.is_none());
    assert_eq!(ed.buffer.cursor_line_col().0, 2);

    // and cancelling puts the cursor back where it started
    ed.run_action("search-line");
    feed(&mut ed, &keys("delt"));
    assert_eq!(ed.buffer.cursor_line_col().0, 3);
    let origin = ed.prompt.as_ref().unwrap().origin.unwrap();
    for cmd in ed.handle_key(Key::Esc) {
        ed.apply(cmd);
    }
    assert_eq!(ed.buffer.cursor, origin);
    // Sanity: it came back to where *this* prompt opened, which is not where
    // the buffer started — otherwise the assertion above would pass on a
    // preview that never moved at all.
    assert_ne!(ed.buffer.cursor, start);
}

#[test]
fn switch_buffer_lists_and_switches() {
    let mut ed = fresh("");
    ed.load("FIRST\n", Some("/tmp/a.rs".into()), None);
    ed.load("SECOND\n", Some("/tmp/b.rs".into()), None);
    // `*scratch*` is a real buffer and stays in the list.
    assert_eq!(ed.buffer_names()[..2], ["b.rs", "a.rs"]);
    assert!(ed.buffer_names().contains(&"*scratch*".to_string()));

    let out = bind_and_press(&mut ed, "SPC j j", "switch-buffer");
    assert!(out.is_empty());
    assert_eq!(ed.prompt.as_ref().map(|p| p.kind), Some(PromptKind::Buffer));

    feed(&mut ed, &keys("a.r"));
    for cmd in ed.handle_key(Key::Enter) {
        ed.apply(cmd);
    }
    assert_eq!(ed.buffer.text.to_string(), "FIRST\n");
    assert_eq!(ed.buffer_names()[..2], ["a.rs", "b.rs"]);
}

/// Previewing visits each highlighted buffer, and none of those visits
/// may count: Esc restores the list as it was, and Enter moves only the
/// buffer picked to the front.
#[test]
fn switcher_previews_do_not_reorder_the_buffer_list() {
    let mut ed = fresh("");
    for f in ["a", "b", "c", "d"] {
        ed.load(f, Some(format!("/tmp/{f}.rs").into()), None);
    }
    let run = |ed: &mut Editor, k: Key| {
        for cmd in ed.handle_key(k) {
            ed.apply(cmd);
        }
    };
    let start = ed.buffer_names();
    assert_eq!(start[..4], ["d.rs", "c.rs", "b.rs", "a.rs"]);

    ed.run_action("switch-buffer");
    run(&mut ed, Key::Ctrl('n'));
    run(&mut ed, Key::Ctrl('n'));
    assert_eq!(ed.buffer.text.to_string(), "a", "the preview shows a");
    run(&mut ed, Key::Esc);
    assert_eq!(ed.buffer.text.to_string(), "d", "Esc goes back");
    assert_eq!(ed.buffer_names(), start, "and leaves the order alone");

    ed.run_action("switch-buffer");
    run(&mut ed, Key::Ctrl('n'));
    run(&mut ed, Key::Ctrl('n'));
    run(&mut ed, Key::Enter);
    assert_eq!(ed.buffer_names()[..4], ["a.rs", "d.rs", "c.rs", "b.rs"]);
}

#[test]
fn completion_style_is_configurable() {
    let mut ed = fresh("");
    ed.apply(EditorCommand::Set { name: "completion-style".into(), value: "telescope".into() });
    assert_eq!(ed.settings.completion_style, crate::CompletionStyle::Center);
    ed.apply(EditorCommand::Set { name: "completion-style".into(), value: "consult".into() });
    assert_eq!(ed.settings.completion_style, crate::CompletionStyle::Bottom);
}

#[test]
fn the_arrows_move_inside_what_was_typed_and_edits_land_there() {
    let mut ed = fresh("");
    ed.open_prompt(PromptKind::Ex);
    feed(&mut ed, &keys("helo world"));
    let text = |ed: &Editor| ed.prompt.as_ref().unwrap().text.clone();

    // Back over " world" and the "o", then the missing "l".
    for _ in 0..7 {
        ed.handle_key(Key::Left);
    }
    feed(&mut ed, &keys("l"));
    assert_eq!(text(&ed), "hello world");

    // Backspace takes the character before the cursor, not the last one.
    ed.handle_key(Key::Backspace);
    assert_eq!(text(&ed), "helo world");

    // ⌥← by word, C-a and C-e to the ends, and typing at each.
    ed.handle_key(Key::Ctrl('e'));
    ed.handle_key(Key::MetaLeft);
    feed(&mut ed, &keys("big "));
    assert_eq!(text(&ed), "helo big world");
    ed.handle_key(Key::Ctrl('a'));
    feed(&mut ed, &keys(">"));
    ed.handle_key(Key::Right);
    ed.handle_key(Key::Ctrl('e'));
    feed(&mut ed, &keys("!"));
    assert_eq!(text(&ed), ">helo big world!");
}

#[test]
fn up_and_down_walk_the_history_of_a_prompt_with_nothing_to_list() {
    let mut ed = fresh("");
    ed.open_prompt(PromptKind::Ex);
    feed(&mut ed, &keys("first"));
    ed.handle_key(Key::Enter);
    ed.open_prompt(PromptKind::Ex);
    ed.handle_key(Key::Up);
    assert_eq!(ed.prompt.as_ref().unwrap().text, "first");
    ed.handle_key(Key::Down);
    assert_eq!(ed.prompt.as_ref().unwrap().text, "");
}

/// The prompt whose answer goes back to Lisp. Core's half of it: open one,
/// feed it candidates, and check that both accepting and cancelling produce
/// the call that reaches the continuation — a cancel that said nothing would
/// leave the closure parked in the image forever.
#[test]
fn a_lisp_prompt_answers_its_continuation_either_way() {
    let mut ed = fresh("");
    ed.apply(EditorCommand::ReadFromMinibuffer {
        id: 7,
        label: "Name: ".into(),
        completing: false,
        previewing: false,
    });
    assert!(!ed.prompt.as_ref().unwrap().kind.completes());
    let out = {
        let mut out = Vec::new();
        for k in [Key::Char('a'), Key::Char('b'), Key::Enter] {
            out = ed.handle_key(k);
        }
        out
    };
    assert_eq!(
        out,
        vec![EditorCommand::CallLisp("(%prompt-reply 7 \"ab\")".into())]
    );
    assert!(ed.prompt.is_none());

    // Escape answers NIL rather than nothing at all.
    ed.apply(EditorCommand::ReadFromMinibuffer {
        id: 8,
        label: "Name: ".into(),
        completing: false,
        previewing: false,
    });
    assert_eq!(
        ed.handle_key(Key::Esc),
        vec![EditorCommand::CallLisp("(%prompt-reply 8 nil)".into())]
    );

    // ...and backspacing past the start is the same gesture.
    ed.apply(EditorCommand::ReadFromMinibuffer {
        id: 9,
        label: "Name: ".into(),
        completing: false,
        previewing: false,
    });
    assert_eq!(
        ed.handle_key(Key::Backspace),
        vec![EditorCommand::CallLisp("(%prompt-reply 9 nil)".into())]
    );

    // A completing prompt draws its box, keeps the order Lisp gave, and
    // answers the highlighted candidate rather than the typed text.
    ed.apply(EditorCommand::ReadFromMinibuffer {
        id: 10,
        label: "Pick: ".into(),
        completing: true,
        previewing: false,
    });
    for c in ["alpha", "beta", "gamma"] {
        ed.apply(EditorCommand::PromptItem(c.into()));
    }
    {
        let p = ed.prompt.as_ref().unwrap();
        assert!(p.kind.completes());
        assert_eq!(p.current(), Some("alpha"));
        assert_eq!(p.matches.len(), 3);
    }
    let out = {
        let mut out = Vec::new();
        for k in [Key::Char('g'), Key::Char('a'), Key::Enter] {
            out = ed.handle_key(k);
        }
        out
    };
    assert_eq!(
        out,
        vec![EditorCommand::CallLisp("(%prompt-reply 10 \"gamma\")".into())]
    );

    // The answer crosses as Lisp *source*, so it has to survive READ.
    ed.apply(EditorCommand::ReadFromMinibuffer {
        id: 11,
        label: "s: ".into(),
        completing: false,
        previewing: false,
    });
    let out = {
        let mut out = Vec::new();
        for k in [Key::Char('"'), Key::Char('\\'), Key::Enter] {
            out = ed.handle_key(k);
        }
        out
    };
    assert_eq!(
        out,
        vec![EditorCommand::CallLisp(
            r#"(%prompt-reply 11 "\"\\")"#.into()
        )]
    );

    // A candidate arriving after the prompt has gone is dropped rather than
    // landing in whatever picker is up next.
    ed.open_prompt(PromptKind::Buffer);
    let before = ed.prompt.as_ref().unwrap().items.len();
    ed.apply(EditorCommand::PromptItem("stray".into()));
    assert_eq!(ed.prompt.as_ref().unwrap().items.len(), before);
}

/// The wheel and the mouse move the highlight as the arrows do: to a row that is
/// there, and with the preview that goes with it.
#[test]
fn the_highlight_can_be_put_on_a_row_and_never_past_the_last() {
    let mut ed = fresh("");
    ed.commands = vec!["aa-one".into(), "aa-two".into(), "aa-three".into()];
    ed.open_prompt(PromptKind::Command);
    feed(&mut ed, &keys("aa-"));
    let at = |ed: &Editor| ed.prompt.as_ref().unwrap().selected;
    ed.point_at_candidate(2);
    assert_eq!(at(&ed), 2);
    ed.point_at_candidate(9999);
    assert_eq!(at(&ed), ed.prompt.as_ref().unwrap().matches.len() - 1);
    // Nothing matches: there is no row to be on.
    feed(&mut ed, &keys("zzz"));
    assert_eq!(ed.point_at_candidate(1), vec![]);
    assert_eq!(at(&ed), 0);
    ed.prompt = None;
    assert_eq!(ed.point_at_candidate(1), vec![]);
}

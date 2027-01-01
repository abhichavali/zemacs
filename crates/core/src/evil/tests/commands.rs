//! Verbs that reach past the grammar: frames, `ace-window`, splits, magit,
//! the dashboard buffer, the eval family, dired, buffer lifetime.

use super::*;

#[test]
fn focusing_another_frame_does_not_swap_their_buffers() {
    // The live buffer belongs to the focused window, so moving focus
    // between frames has to park it and adopt the new frame's window. A
    // bare `focus_frame = i` drags the buffer along, and clicking between
    // two frames swaps what they were showing.
    let mut ed = Editor::new();
    ed.load("FIRST\n", Some("/tmp/a.rs".into()), None);
    assert_eq!(ed.buffer.name(), "a.rs");

    ed.apply(EditorCommand::NewFrame); // frame 1, on the dashboard
    assert_eq!(ed.buffer.name(), "*dashboard*");

    ed.apply(EditorCommand::FocusFrame(0));
    assert_eq!(ed.buffer.name(), "a.rs", "frame 0 kept its file");
    assert_eq!(ed.buffer.text.to_string(), "FIRST\n");

    ed.apply(EditorCommand::FocusFrame(1));
    assert_eq!(ed.buffer.name(), "*dashboard*", "frame 1 kept its dashboard");

    // out of range is ignored rather than panicking
    ed.apply(EditorCommand::FocusFrame(99));
    assert_eq!(ed.focus_frame, 1);
}

#[test]
fn ace_window_switches_with_two_and_labels_with_more() {
    let mut ed = fresh("x");
    // one window: nothing to choose
    assert_eq!(
        ed.run_action("ace-window"),
        vec![EditorCommand::FocusNextWindow]
    );
    assert!(ed.ace.is_none());

    ed.apply(EditorCommand::SplitWindow(crate::frame::Split::Columns));
    assert_eq!(
        ed.run_action("ace-window"),
        vec![EditorCommand::FocusNextWindow],
        "two windows still just toggles"
    );

    // three: labels come up and the next key picks one
    ed.apply(EditorCommand::SplitWindow(crate::frame::Split::Rows));
    ed.run_action("ace-window");
    let labels = ed.ace.clone().expect("labels are up");
    assert_eq!(labels.len(), 3);
    let (key, want) = labels[2];
    assert_eq!(
        ed.handle_key(Key::Char(key)),
        vec![EditorCommand::FocusWindow(want)]
    );
    assert!(ed.ace.is_none(), "labels are consumed");

    // a key that is not a label cancels rather than doing something else
    ed.run_action("ace-window");
    let out = ed.handle_key(Key::Char('Z'));
    assert!(!out.iter().any(|c| matches!(c, EditorCommand::FocusWindow(_))));
    assert!(ed.ace.is_none());
    assert_eq!(ed.buffer.text.to_string(), "x", "and edits nothing");
}

#[test]
fn line_number_and_overflow_settings_are_configurable() {
    let mut ed = fresh("");
    ed.apply(EditorCommand::SetLineOverflow("wrap".into()));
    assert_eq!(ed.settings.line_overflow, crate::LineOverflow::Wrap);
    ed.apply(EditorCommand::SetLineOverflow("truncate".into()));
    assert_eq!(ed.settings.line_overflow, crate::LineOverflow::Truncate);
    ed.apply(EditorCommand::SetLineOverflow("sideways".into()));
    assert!(ed.status.contains("unknown line overflow"));

    assert!(!ed.settings.relative_line_numbers);
    ed.apply(EditorCommand::Set { name: "relative-line-numbers".into(), value: "t".into() });
    assert!(ed.settings.relative_line_numbers);
}

#[test]
fn magit_verbs_become_git_commands_and_keep_motions() {
    let mut ed = fresh("");
    assert_eq!(
        ed.run_action("magit-status"),
        vec![EditorCommand::Git("status".into())]
    );
    assert_eq!(
        ed.run_action("magit-commit-finish"),
        vec![EditorCommand::Git("commit-finish".into())]
    );

    // The status buffer gets its own mode, so `s`/`u`/`c` can be staging
    // rather than substitute/undo/change...
    ed.show_special(crate::BufferKind::Magit, "line one\nline two\nline three");
    assert_eq!(ed.mode, Mode::Magit);
    assert_eq!(ed.buffer.name(), "*magit*");
    ed.apply(EditorCommand::BindKey {
        mode: "magit".into(),
        keys: "s".into(),
        command: "magit-stage".into(),
    });
    assert_eq!(
        ed.handle_key(Key::Char('s')),
        vec![EditorCommand::Git("stage".into())]
    );

    // ...while the vim motions still work, because the keymap is consulted
    // before the built-in grammar rather than replacing it.
    feed(&mut ed, &keys("j"));
    assert_eq!(ed.buffer.cursor_line_col().0, 1);
    feed(&mut ed, &keys("G"));
    assert_eq!(ed.buffer.cursor_line_col().0, 2);
}

#[test]
fn refreshing_the_status_buffer_reuses_it_and_holds_the_line() {
    let mut ed = fresh("");
    ed.show_special(crate::BufferKind::Magit, "a\nb\nc\n");
    feed(&mut ed, &keys("jj"));
    assert_eq!(ed.buffer.cursor_line_col().0, 2);
    let id = ed.buffer.id;

    // staging something re-renders; the cursor must not jump to the top
    ed.show_special(crate::BufferKind::Magit, "a\nb\nc\nd\n");
    assert_eq!(ed.buffer.id, id, "one *magit*, not one per refresh");
    assert_eq!(ed.buffer.cursor_line_col().0, 2);
    assert_eq!(
        ed.buffer_names().iter().filter(|n| *n == "*magit*").count(),
        1
    );
}

/// What a click on a row does is what Enter on it does, and leaves the highlight there.
#[test]
fn picking_a_dashboard_row_chooses_it_and_does_what_it_is_for() {
    let mut ed = Editor::new();
    let quit = ed.dashboard.entries().iter().position(|i| i.action == "quit").expect("a way out");
    let clicked = ed.dashboard_pick(quit);
    assert_eq!(ed.dashboard.selected, quit);
    assert_eq!(clicked, ed.handle_key(Key::Enter));
    assert!(!clicked.is_empty());
    // One that is not there, a menu having changed since it was drawn.
    assert!(ed.dashboard_pick(99).is_empty());
    assert_eq!(ed.dashboard.selected, quit);
}

#[test]
fn dashboard_is_a_buffer_you_can_switch_to() {
    let mut ed = Editor::new();
    assert!(ed.buffer_names().contains(&"*dashboard*".to_string()));
    assert!(ed.buffer_names().contains(&"*scratch*".to_string()));

    // leaving it and coming back via the switcher restores dashboard mode
    ed.load("code\n", Some("/tmp/a.rs".into()), None);
    assert_eq!(ed.mode, Mode::Normal);
    let at = ed
        .buffer_names()
        .iter()
        .position(|n| n == "*dashboard*")
        .expect("dashboard in the buffer list");
    ed.apply(EditorCommand::SwitchBuffer(at));
    assert_eq!(ed.mode, Mode::Dashboard);
    assert_eq!(ed.buffer.name(), "*dashboard*");
}

#[test]
fn opening_a_file_from_the_dashboard_keeps_the_dashboard() {
    // The dashboard buffer is empty and pathless, so a naive "is this a
    // throwaway scratch?" check would recycle it and lose it.
    let mut ed = Editor::new();
    ed.load("code\n", Some("/tmp/a.rs".into()), None);
    assert!(ed.buffer_names().contains(&"*dashboard*".to_string()));
}

#[test]
fn ctrl_enter_splits_side_by_side_and_ctrl_meta_enter_stacks() {
    let mut ed = fresh("hello");
    for cmd in ed.handle_key(Key::CtrlEnter) {
        ed.apply(cmd);
    }
    let area = crate::Rect::new(0, 0, 800, 600);
    let panes = ed.frame().panes(area);
    assert_eq!(panes.len(), 2);
    assert!(panes[0].rect.x < panes[1].rect.x, "side by side");
    assert_eq!(panes[0].rect.y, panes[1].rect.y);

    for cmd in ed.handle_key(Key::CtrlMetaEnter) {
        ed.apply(cmd);
    }
    let panes = ed.frame().panes(area);
    assert_eq!(panes.len(), 3);
}

#[test]
fn a_split_shows_the_same_buffer_and_windows_scroll_independently() {
    let mut ed = fresh("a\nb\nc\nd\ne\nf\ng\nh");
    ed.view.viewport_lines = 3;
    let first = ed.frame().current;
    ed.apply(EditorCommand::SplitWindow(crate::frame::Split::Columns));
    let second = ed.frame().current;
    assert_ne!(first, second);
    assert_eq!(
        ed.frame().window(first).unwrap().buffer,
        ed.frame().window(second).unwrap().buffer,
    );

    // scroll in the focused window, then look at the other one
    ed.apply(EditorCommand::ScrollLines(4));
    let moved = ed.view.scroll;
    assert!(moved > 0);
    ed.apply(EditorCommand::FocusNextWindow);
    assert_eq!(ed.frame().current, first);
    assert_eq!(ed.view.scroll, 0, "the other window kept its own scroll");
}

#[test]
fn closing_the_last_window_is_refused() {
    let mut ed = fresh("x");
    ed.apply(EditorCommand::CloseWindow);
    assert_eq!(ed.frame().windows.len(), 1);
    assert!(ed.status.contains("cannot close"));

    ed.apply(EditorCommand::SplitWindow(crate::frame::Split::Rows));
    ed.apply(EditorCommand::CloseWindow);
    assert_eq!(ed.frame().windows.len(), 1);
}

#[test]
fn new_frame_opens_on_the_dashboard() {
    let mut ed = Editor::new();
    ed.load("code\n", Some("/tmp/a.rs".into()), None);
    assert_eq!(ed.frames.len(), 1);

    let out = bind_and_press(&mut ed, "SPC n f", "new-frame");
    for cmd in out {
        ed.apply(cmd);
    }
    assert_eq!(ed.frames.len(), 2);
    assert_eq!(ed.focus_frame, 1);
    assert_eq!(ed.mode, Mode::Dashboard);
    assert_eq!(ed.buffer.name(), "*dashboard*");

    // and the first frame still has the file
    assert!(ed.buffer_names().contains(&"a.rs".to_string()));
}

fn lisp_of(cmds: &[EditorCommand]) -> Option<String> {
    cmds.iter().find_map(|c| match c {
        EditorCommand::CallLisp(s) => Some(s.clone()),
        _ => None,
    })
}

#[test]
fn eval_last_sexp_sends_the_form_under_point() {
    let mut ed = fresh("(message \"a\")\n(+ 1 2)\n");
    feed(&mut ed, &keys("G$"));
    let out = ed.run_action("eval-last-sexp");
    assert_eq!(lisp_of(&out).as_deref(), Some("(+ 1 2)"));

    // from the first line it picks the first form, not the last
    feed(&mut ed, &keys("gg$"));
    let out = ed.run_action("eval-last-sexp");
    assert_eq!(lisp_of(&out).as_deref(), Some("(message \"a\")"));
}

#[test]
fn the_sexp_scan_ignores_parens_in_strings_and_comments() {
    let b = Buffer::from_str("(a \")\") ; )))\n");
    assert_eq!(b.last_top_level_form(b.len_chars()), Some((0, 7)));
    assert_eq!(b.slice_string(0, 7), "(a \")\")");

    // an unclosed form is not offered
    let open = Buffer::from_str("(a (b ");
    assert_eq!(open.last_top_level_form(open.len_chars()), None);

    // escaped quote inside a string does not end it
    let esc = Buffer::from_str("(f \"x\\\"(\") ");
    assert!(esc.last_top_level_form(esc.len_chars()).is_some());
}

#[test]
fn eval_buffer_and_region_send_the_right_text() {
    let mut ed = fresh("(one)\n(two)\n");
    let out = ed.run_action("eval-buffer");
    assert_eq!(lisp_of(&out).as_deref(), Some("(one)\n(two)\n"));

    // visual selection wins
    feed(&mut ed, &keys("ggv$"));
    let out = ed.run_action("eval-region");
    assert_eq!(lisp_of(&out).as_deref(), Some("(one)"));

    let mut empty = fresh("   \n");
    assert!(lisp_of(&empty.run_action("eval-buffer")).is_none());
}

#[test]
fn eval_dwim_picks_selection_then_form_then_buffer() {
    // no parens anywhere: falls back to the whole buffer
    let mut plain = fresh("just text\n");
    assert_eq!(
        lisp_of(&plain.run_action("eval-dwim")).as_deref(),
        Some("just text\n")
    );

    // a complete form under point wins over the buffer
    let mut forms = fresh("(a)\n(b)\n");
    feed(&mut forms, &keys("G$"));
    assert_eq!(lisp_of(&forms.run_action("eval-dwim")).as_deref(), Some("(b)"));

    // and a selection wins over everything
    feed(&mut forms, &keys("ggv$"));
    assert_eq!(lisp_of(&forms.run_action("eval-dwim")).as_deref(), Some("(a)"));
}

/// A visual selection in dired — `V`, or a mouse drag — ends back in dired,
/// not in a plain Normal buffer that has lost every dired key.
#[test]
fn leaving_visual_in_dired_stays_dired() {
    let mut ed = fresh("");
    ed.show_special(crate::BufferKind::Dired, "a\nb\n");
    assert_eq!(ed.mode, Mode::Dired);
    feed(&mut ed, &keys("V"));
    assert!(ed.mode.is_visual());
    feed(&mut ed, &[Key::Esc]);
    assert_eq!(ed.mode, Mode::Dired);
}

/// Killing the buffer in one pane must not fill it with the buffer the
/// other pane already shows — two panes on one buffer is `M-o` doing
/// nothing visible.
#[test]
fn killing_a_buffer_in_a_split_does_not_duplicate_the_other_pane() {
    let mut ed = fresh("");
    for f in ["a", "b", "c", "d"] {
        ed.load(f, Some(format!("/tmp/{f}.rs").into()), None);
    }
    ed.apply(EditorCommand::SplitWindow(frame::Split::Columns));
    ed.switch_buffer_id(ed.buffer_ids()[2]); // b.rs in the new pane
    ed.apply(EditorCommand::FocusNextWindow); // back to d.rs, b.rs now first
    assert_eq!(ed.buffer_names()[..2], ["d.rs", "b.rs"]);
    ed.kill_buffer(0);
    assert_eq!(ed.buffer.text.to_string(), "c");
    ed.apply(EditorCommand::FocusNextWindow);
    assert_eq!(ed.buffer.text.to_string(), "b", "the other pane kept b");
}

#[test]
fn reopening_a_file_switches_instead_of_duplicating() {
    let mut ed = fresh("");
    ed.load("FIRST\n", Some("/tmp/a.rs".into()), None);
    ed.load("SECOND\n", Some("/tmp/b.rs".into()), None);
    ed.load("FIRST\n", Some("/tmp/a.rs".into()), None);
    assert_eq!(ed.buffer_names()[..2], ["a.rs", "b.rs"]);
    assert_eq!(ed.buffer.text.to_string(), "FIRST\n");
}

#[test]
fn undo_history_travels_with_its_buffer() {
    let mut ed = fresh("");
    ed.load("aaa", Some("/tmp/a.rs".into()), None);
    feed(&mut ed, &keys("x")); // "aa"
    ed.load("bbb", Some("/tmp/b.rs".into()), None);
    feed(&mut ed, &keys("x")); // "bb"

    // undo in b affects only b
    feed(&mut ed, &keys("u"));
    assert_eq!(ed.buffer.text.to_string(), "bbb");

    ed.switch_buffer(1);
    assert_eq!(ed.buffer.text.to_string(), "aa");
    feed(&mut ed, &keys("u"));
    assert_eq!(ed.buffer.text.to_string(), "aaa");
}

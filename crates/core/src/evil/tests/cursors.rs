//! Several cursors, see `evil/cursors.rs`.
//!
//! Text is written with a `|` in front of every character a cursor is on, both
//! going in and coming out, so a test says where the cursors were left as well
//! as what they did. The first `|` going in is the lead.

use super::*;
use crate::evil::cursors::Cursors;

/// `ciwfoo<esc>`: a character is itself, `<…>` is a token, `<lt>` a `<`.
fn typed(keys: &str) -> Vec<Key> {
    let mut out = Vec::new();
    let mut rest = keys;
    while let Some(c) = rest.chars().next() {
        match rest.strip_prefix('<').and_then(|r| r.split_once('>')) {
            Some((name, after)) => {
                out.push(match name {
                    "lt" => Key::Char('<'),
                    "M-bs" => Key::MetaBackspace,
                    _ => Key::from_token(&format!("<{name}>"))
                        .or_else(|| Key::from_token(name))
                        .unwrap_or_else(|| panic!("no key called {name}")),
                });
                rest = after;
            }
            None => {
                out.push(Key::Char(c));
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

fn press(ed: &mut Editor, keys: &str) {
    feed(ed, &typed(keys));
}

fn open(marked: &str) -> Editor {
    let mut at = Vec::new();
    let mut text = String::new();
    for c in marked.chars() {
        match c {
            '|' => at.push(text.chars().count()),
            c => text.push(c),
        }
    }
    let mut ed = fresh(&text);
    ed.apply(EditorCommand::Cursors(Cursors::Set(at)));
    ed
}

fn show(ed: &Editor) -> String {
    let mut at = ed.cursors();
    at.sort_unstable();
    let mut text: Vec<char> = ed.buffer.text.chars().collect();
    for p in at.into_iter().rev() {
        text.insert(p, '|');
    }
    text.into_iter().collect()
}

/// From `before`, `keys` leaves `after`.
#[track_caller]
fn check(before: &str, keys: &str, after: &str) {
    let mut ed = open(before);
    press(&mut ed, keys);
    assert_eq!(show(&ed), after, "{keys:?} from {before:?}");
}

fn text(ed: &Editor) -> String {
    ed.buffer.text.to_string()
}

// --- choosing them ------------------------------------------------------

/// The whole of the everyday gesture, and one `u` takes all of it back.
#[test]
fn command_d_takes_the_word_then_the_next_ones_and_a_change_lands_on_each() {
    let mut ed = open("let f|oo = foo + foo;\nfoobar foo\n");
    press(&mut ed, "<M-d>");
    assert_eq!((ed.mode, ed.selection()), (Mode::Visual, Some((4, 7))));
    assert_eq!(ed.cursors().len(), 1, "the first press only selects");
    press(&mut ed, "<M-d><M-d>");
    assert_eq!(ed.selection_ranges(), [(4, 7), (10, 13), (16, 19)]);
    assert_eq!(ed.buffer.cursor, 18, "the newest leads, so the view follows it");
    press(&mut ed, "cbar");
    assert_eq!(text(&ed), "let bar = bar + bar;\nfoobar foo\n");
    assert_eq!((ed.mode, ed.cursors().len()), (Mode::Insert, 3));
    press(&mut ed, "<esc>");
    assert_eq!((ed.mode, ed.cursors().len()), (Mode::Normal, 3));
    press(&mut ed, "u");
    assert_eq!(text(&ed), "let foo = foo + foo;\nfoobar foo\n");
    press(&mut ed, "<C-r>");
    assert_eq!(text(&ed), "let bar = bar + bar;\nfoobar foo\n");
}

#[test]
fn a_bare_word_looks_for_whole_words_and_a_selection_for_the_text() {
    // Started from the word, `foobar` is not a match and the search goes round
    // the end of the file.
    check("foo foobar f|oo", "<M-d><M-d>", "fo|o foobar fo|o");
    // Selected by hand, it is.
    check("|foo foobar foo", "ve<M-d>", "fo|o fo|obar foo");
    // A selection moved off the word it started as is text from there on.
    check("|foo food fo", "<M-d>h<M-d>", "f|oo f|ood fo");
    // And with none left, it says so and keeps what there is.
    let mut ed = open("one |two two");
    press(&mut ed, "<M-d><M-d><M-d>");
    assert_eq!(ed.cursors().len(), 2);
    assert_eq!(ed.status, "no more places like it");
    let mut ed = open("one | two");
    press(&mut ed, "<M-d>");
    assert_eq!((ed.mode, ed.status.as_str()), (Mode::Normal, "no word here"));
}

#[test]
fn a_backwards_selection_keeps_its_direction_and_a_line_matches_only_lines() {
    let mut ed = open("abc abc");
    ed.apply(EditorCommand::MoveTo(2));
    press(&mut ed, "vb<M-d>");
    assert_eq!(show(&ed), "|abc |abc");
    assert_eq!(ed.selection_ranges(), [(0, 3), (4, 7)]);
    check("|ab\nxab\nab\n", "V<M-d>d", "|xab\n|");
}

#[test]
fn command_shift_d_takes_every_one_and_stays_put() {
    let mut ed = open("a\nfoo foo\n|foo\nfoo foos\n");
    press(&mut ed, "<M-D>");
    assert_eq!(ed.cursors()[0], 12, "the lead has not moved");
    assert_eq!(ed.cursors().len(), 4);
    press(&mut ed, "d");
    assert_eq!(text(&ed), "a\n \n\n foos\n");
}

#[test]
fn a_match_can_be_skipped() {
    check("|x x x x", "<M-d><M-d><M-n>", "|x x |x x");
    // With one cursor it is a way to walk the matches.
    check("|x y x", "<M-d><M-n>d", "x y| ");
}

#[test]
fn cursors_stack_down_and_up_and_a_short_line_does_not_pull_in_the_rest() {
    check("abc|def\nxy\nabcdef\n", "<M-j><M-j>", "abc|def\nx|y\nabc|def\n");
    check("abcdef\n\nabc|def\n", "<M-k><M-k>", "abc|def\n|\nabc|def\n");
    // Off the end of the file there is nothing to add.
    check("ab\n|cd\n", "<M-j>", "ab\n|cd\n");
    // A selection comes along.
    let mut ed = open("a|bcd\nabcd\n");
    press(&mut ed, "vl<M-j>");
    assert_eq!(ed.selection_ranges(), [(1, 3), (6, 8)]);
}

#[test]
fn a_selection_of_lines_becomes_a_cursor_on_each() {
    let mut ed = open("|  a\nbb\n\n  cc\nd\n");
    press(&mut ed, "Vjjj<M-L>");
    assert_eq!(show(&ed), "  |a\n|bb\n|\n  |cc\nd\n");
    assert_eq!(ed.buffer.cursor, 10, "the lead is where the cursor was");
    press(&mut ed, "I- <esc>A.<esc>");
    assert_eq!(text(&ed), "  - a.\n- bb.\n- .\n  - cc.\nd\n");
    press(&mut ed, "uu");
    assert_eq!(text(&ed), "  a\nbb\n\n  cc\nd\n");
    // Charwise, and from the bottom up; and the left edge of a block.
    check("ab\nc|d\n", "vk<M-L>", "|ab\n|cd\n");
    check("a|bc\nabc\n", "<C-v>jl<M-L>", "a|bc\na|bc\n");
    check("a|b\n", "<M-L>", "a|b\n");
}

#[test]
fn a_click_adds_one_and_a_second_click_takes_it_away() {
    let mut ed = open("|abcdef");
    let toggle = |ed: &mut Editor, at| ed.apply(EditorCommand::Cursors(Cursors::Toggle(at)));
    toggle(&mut ed, 3);
    assert_eq!((show(&ed).as_str(), ed.buffer.cursor), ("|abc|def", 3));
    toggle(&mut ed, 3);
    assert_eq!(show(&ed), "|abcdef");
    toggle(&mut ed, 0);
    assert_eq!(show(&ed), "|abcdef", "the last one stays");
    toggle(&mut ed, 4);
    press(&mut ed, "x");
    assert_eq!(text(&ed), "bcdf");
}

// --- going back to one ---------------------------------------------------

#[test]
fn esc_leaves_the_mode_first_and_the_cursors_second() {
    let mut ed = open("|ab |ab");
    press(&mut ed, "ix<esc>");
    assert_eq!((ed.mode, ed.cursors().len()), (Mode::Normal, 2));
    press(&mut ed, "v<esc>");
    assert_eq!((ed.mode, ed.cursors().len()), (Mode::Normal, 2));
    press(&mut ed, "d<esc>");
    assert_eq!(ed.cursors().len(), 2, "that one took back the `d`");
    press(&mut ed, "<esc>");
    assert_eq!(ed.cursors().len(), 1);
    press(&mut ed, "x");
    assert_eq!(text(&ed), "ab xab");
}

#[test]
fn a_search_a_colon_line_and_another_buffer_or_window_leave_one_cursor() {
    for keys in [":", "/", "?"] {
        let mut ed = open("|ab |ab");
        press(&mut ed, keys);
        assert!(ed.prompt.is_some());
        assert_eq!(ed.cursors().len(), 1, "{keys}");
    }
    let mut ed = open("|ab |ab");
    press(&mut ed, "<C-w>s");
    assert_eq!(ed.cursors().len(), 2, "a split is the same window, smaller");
    press(&mut ed, "<C-w>w");
    assert_eq!(ed.cursors().len(), 1);
    let mut ed = open("|ab |ab");
    ed.apply(EditorCommand::CreateBuffer("*x*".into()));
    ed.apply(EditorCommand::SwitchBuffer(1));
    assert_eq!((text(&ed).as_str(), ed.cursors().len()), ("ab ab", 1));
}

/// `M-x` is how a command without a key is reached, and some are about cursors.
#[test]
fn a_command_prompt_opens_once_and_keeps_them() {
    let mut ed = open("|ab ab");
    feed(&mut ed, &typed("v<M-d>"));
    let cmds = ed.run_action("execute-command");
    assert!(cmds.is_empty() && ed.prompt.is_some());
    press(&mut ed, "cursors-clear<ret>");
    assert_eq!((ed.cursors().len(), ed.prompt.is_some()), (1, false));
}

// --- editing at every one --------------------------------------------------

#[test]
fn every_editing_key_acts_at_every_cursor() {
    for (before, keys, after) in [
        // Motions, with counts.
        ("|ab cd\n|ab cd\n", "w", "ab |cd\nab |cd\n"),
        ("|abcd\n|abcd\n", "2l", "ab|cd\nab|cd\n"),
        ("|ab cd\n|ab\n", "$", "ab c|d\na|b\n"),
        ("|a,b,c\n|x,y,z\n", "2f,", "a,b|,c\nx,y|,z\n"),
        ("|a,b,c\n|x,y,z\n", "t,;", "|a,b,c\n|x,y,z\n"),
        // Each finds its own; one that finds nothing stays.
        ("|a b\n|a c\n", "fb", "a |b\n|a c\n"),
        // Operators and objects.
        ("|ab cd\n|ab cd\n", "dw", "|cd\n|cd\n"),
        ("a|b cd\na|b cd\n", "ciwX<esc>", "|X cd\n|X cd\n"),
        ("f(|a, b)\ng(|c)\n", "di(", "f(|)\ng(|)\n"),
        ("|a\nb\n|c\nd\n", "dd", "|b\n|d\n"),
        ("|a\nb\nc\n|d\ne\nf\n", "2dd", "|c\n|f\n"),
        ("a|bc\na|bc\n", "D", "|a\n|a\n"),
        ("a|bc\na|bc\n", "Cx<esc>", "a|x\na|x\n"),
        ("|abc\n|abc\n", "2x", "|c\n|c\n"),
        ("|abc\n|abc\n", "rz", "|zbc\n|zbc\n"),
        ("|abc\n|abc\n", "~", "A|bc\nA|bc\n"),
        ("|a\nb\n|c\nd\n", "J", "a| b\nc| d\n"),
        ("|a\n|b\n", ">>", "    |a\n    |b\n"),
        ("|n 1\n|n 7\n", "3<C-a>", "n |4\nn 1|0\n"),
        // Into Insert.
        ("a|b\na|b\n", "ix<esc>", "a|xb\na|xb\n"),
        ("|ab\n|ab\n", "ax<esc>", "a|xb\na|xb\n"),
        ("  a|b\n  a|b\n", "Ix<esc>", "  |xab\n  |xab\n"),
        ("|ab\n|ab\n", "Ax<esc>", "ab|x\nab|x\n"),
        ("  |ab\n|cd\n", "ox<esc>", "  ab\n  |x\ncd\n|x\n"),
        ("  |ab\n|cd\n", "Ox<esc>", "  |x\n  ab\n|x\ncd\n"),
        ("|ab\n|ab\n", "axy<bs><bs>z<esc>", "a|zb\na|zb\n"),
        ("  a|b\nc|d\n", "i<ret><esc>", "  a\n|b\nc\n|d\n"),
        ("  a|b\nc|d\n", "a<ret>x<esc>", "  ab\n  |x\ncd\n|x\n"),
        ("|abc\n|abc\n", "Rxy<esc>", "x|yc\nx|yc\n"),
        // Visual, each with its own selection.
        ("|ab cd\n|a cd\n", "viwd", "| cd\n| cd\n"),
        ("|ab cd\n|a cd\n", "viwU", "|AB cd\n|A cd\n"),
        ("|abc\n|abc\n", "vlrx", "|xxc\n|xxc\n"),
        ("|a\nb\n|c\nd\n", "Vjd", "|"),
        ("|abc\nabc\n|abc\nabc\n", "<C-v>jd", "|bc\nbc\n|bc\nbc\n"),
        ("|abc\nabc\n|abc\nabc\n", "<C-v>jIx<esc>", "|xabc\nxabc\n|xabc\nxabc\n"),
    ] {
        check(before, keys, after);
    }
}

#[test]
fn two_cursors_on_one_line_do_not_trip_over_each_other() {
    check("a|b c|d", "ixy<esc>", "ax|yb cx|yd");
    // The last of them is pulled back off the end of the line, onto the second.
    check("|a |b |c", "x", "| | ");
    check("|a, |b, |c", "a!<esc>", "a|!, b|!, c|!");
    check("|ab |cd ef", "dw", "|ef");
    check("|ab-|cd", "yl", "|ab-|cd");
    check("|ab |cd", "ylp", "a|ab c|cd");
    check("|ab |cd", "i<ret><esc>", "\n|ab \n|cd");
    check("ab| cd| ef", "i<bs><esc>", "|a |c ef");
    // Backspaced into each other they are one, and the next key is typed once.
    check("a|b|c", "i<bs><bs>x<esc>", "|xc");
}

#[test]
fn cursors_that_meet_become_one_and_none_acts_twice_on_the_same_text() {
    check("a|b|c\nd\ne\n", "dd", "|d\ne\n");
    check("a|b|c\nd\n", "cchi<esc>", "h|i\nd\n");
    check("a|b|c\nd\n", ">>", "    |abc\nd\n");
    check("a|b|c d", "diw", "| d");
    check("a|b|c", "$", "ab|c");
    check("|ab|c", "0", "|abc");
    check("|a|bcdef", "3x", "|def");
    // Selections that grow into each other are one selection.
    let mut ed = open("|ab |cd ef");
    press(&mut ed, "vee");
    assert_eq!(ed.selection_ranges(), [(0, 8)]);
    press(&mut ed, "d");
    assert_eq!(show(&ed), "|");
    check("|a\n|b\nc\nd\n", "Vj>", "    |a\n    b\n    c\nd\n");
}

#[test]
fn the_ends_of_the_file_and_empty_lines_are_places_too() {
    check("|\n|\n|", "ix<esc>", "|x\n|x\n|x");
    check("|\n|\n|a", "x", "|\n|\n|");
    check("a|b\n|\n", "<bs>", "a|b\n|\n");
    check("|a\n|", "Ab<esc>", "a|b\n|b");
    check("|a\n|b", "dd", "|");
    check("|a\n|b", "ylp", "a|a\nb|b");
    check("|", "ix<esc>", "|x");
}

// --- registers ------------------------------------------------------------

#[test]
fn each_cursor_pastes_what_it_yanked() {
    check("|ab cd\n|ef gh\n", "yiwwviwp", "ab a|b\nef e|f\n");
    check("|ab cd\n|ef gh\n", "dw$p", "cdab| \nghef| \n");
    check("|a\n|b\n", "yyp", "a\n|a\nb\n|b\n");
    check("|a b\n|c d\n", "xwp", " b|a\n d|c\n");
    // What a mirror of the clipboard sees is the lead's...
    let mut ed = open("|ab\n|cd\n");
    press(&mut ed, "yy");
    assert_eq!(ed.register().0, "ab\n");
    // ...and what arrives from the clipboard, or Lisp, is everybody's.
    ed.adopt_register("Z".into(), false);
    press(&mut ed, "p");
    assert_eq!(text(&ed), "aZb\ncZd\n");
    ed.apply(EditorCommand::SetRegister { text: "Y".into(), linewise: false });
    press(&mut ed, "p");
    assert_eq!(text(&ed), "aZYb\ncZYd\n");
}

/// Named registers, marks and the jump list are the editor's, and the lead's
/// to write: otherwise what is in them depends on who was last.
#[test]
fn a_named_register_and_a_mark_are_the_leads() {
    let mut ed = open("|ab\n|cd\n");
    press(&mut ed, "\"ayyma<esc>");
    assert_eq!(ed.cursors().len(), 1);
    press(&mut ed, "G\"ap");
    assert_eq!(text(&ed), "ab\ncd\nab\n");
    press(&mut ed, "`a");
    assert_eq!(ed.buffer.cursor, 0);
}

// --- undo ------------------------------------------------------------------

#[test]
fn one_undo_takes_back_every_cursors_edit_and_puts_the_cursors_back() {
    let mut ed = open("|ab ab\n|ab ab\n");
    press(&mut ed, "wciwlong<esc>");
    assert_eq!(show(&ed), "ab lon|g\nab lon|g\n");
    press(&mut ed, "u");
    assert_eq!(show(&ed), "ab |ab\nab |ab\n");
    press(&mut ed, "<C-r>");
    assert_eq!(show(&ed), "ab lon|g\nab lon|g\n");
    // Merged by the edit, and two again once it is undone.
    let mut ed = open("a|b|c\nd\n");
    press(&mut ed, "dd");
    assert_eq!(show(&ed), "|d\n");
    press(&mut ed, "u");
    assert_eq!(text(&ed), "abc\nd\n");
}

#[test]
fn an_insert_session_is_one_step_and_an_undo_after_esc_stays_at_one_cursor() {
    let mut ed = open("|a\n|b\n");
    press(&mut ed, "ixy<ret>z<esc>");
    assert_eq!(text(&ed), "xy\nza\nxy\nzb\n");
    press(&mut ed, "<esc>u");
    assert_eq!(text(&ed), "a\nb\n");
    assert_eq!(ed.cursors().len(), 1);
    // A change from before there were several is undone with one.
    let mut ed = open("|ab ab");
    press(&mut ed, "xv<M-d><esc>");
    assert_eq!(ed.cursors().len(), 2);
    press(&mut ed, "u");
    assert_eq!((text(&ed).as_str(), ed.cursors().len()), ("ab ab", 1));
}

// --- the dot and macros -----------------------------------------------------

#[test]
fn the_dot_repeats_the_change_at_every_cursor() {
    check("|ab ab ab\n|ab ab ab\n", "ciwx<esc>w.w.", "x x |x\nx x |x\n");
    check("|a b c d\n|a b c d\n", "dw2.", "|d\n|d\n");
    // And it repeats the change, not the keys that chose the cursors.
    let mut ed = open("|foo foo\nbar bar\n");
    press(&mut ed, "<M-d><M-d>cx<esc>");
    assert_eq!(show(&ed), "|x |x\nbar bar\n");
    press(&mut ed, "<esc>jb.");
    assert_eq!(text(&ed), "x x\nx bar\n");
    let mut ed = open("|a\nb\nc\nd\n");
    press(&mut ed, "Vj<M-L>I-<esc><esc>j.");
    assert_eq!(text(&ed), "-a\n-b\n-c\nd\n");
}

#[test]
fn a_macro_runs_at_every_cursor_and_is_recorded_once() {
    // Recorded with one, played at two, and undone in one.
    let mut ed = open("|a b\na b\na b\n");
    press(&mut ed, "qqxAz<esc>0jq");
    assert_eq!(text(&ed), " bz\na b\na b\n");
    ed.apply(EditorCommand::Cursors(Cursors::Set(vec![4, 8])));
    press(&mut ed, "@q");
    assert_eq!(text(&ed), " bz\n bz\n bz\n");
    press(&mut ed, "u");
    assert_eq!(text(&ed), " bz\na b\na b\n");
    // Recorded with two.
    let mut ed = open("|ab ab\n|ab ab\n");
    press(&mut ed, "qqxwq@q");
    assert_eq!(text(&ed), "b b\nb b\n");
    press(&mut ed, "<esc>u0@q");
    assert_eq!(ed.cursors().len(), 1);
    // A macro that makes them.
    let mut ed = open("|ab ab\nab ab\n");
    press(&mut ed, "qq<M-d><M-d>cx<esc><esc>q");
    assert_eq!(text(&ed), "x x\nab ab\n");
    press(&mut ed, "j0@q");
    assert_eq!(text(&ed), "x x\nx x\n");
}

// --- cursors that could not do what the others did ----------------------------

/// What is typed at the others must not be read as commands by the one that is
/// still in Normal: `o` would open a line there and `d` delete.
#[test]
fn a_cursor_with_nothing_to_change_sits_the_typing_out() {
    check("|ab\n|\n|ab\n", "cwodd<esc>x", "o|d\n|\no|d\n");
    // The lead is the one with nothing to do, so another leads.
    let mut ed = open("|\n|ab\n|ab\n");
    press(&mut ed, "cw");
    assert_eq!(ed.mode, Mode::Insert);
    press(&mut ed, "odd<esc>");
    assert_eq!(text(&ed), "\nodd\nodd\n");
    assert_eq!(ed.cursors().len(), 3, "and it is back for the next command");
}

#[test]
fn a_binding_to_lisp_runs_once() {
    let mut ed = open("|ab\n|ab\n");
    let cmds = bind_and_press(&mut ed, "K", "describe-thing");
    assert_eq!(cmds, [EditorCommand::CallLisp("(describe-thing)".into())]);
    assert_eq!(ed.cursors().len(), 2);
}

#[test]
fn a_read_only_buffer_is_moved_in_and_not_changed() {
    let mut ed = open("|ab\n|ab\n");
    ed.buffer.read_only = true;
    press(&mut ed, "lxix");
    assert_eq!((show(&ed).as_str(), ed.mode), ("a|b\na|b\n", Mode::Normal));
}

/// The popup is the lead's. `<tab>` and `<ret>` answer it there and are not
/// typed anywhere, and what it puts in goes wherever the same word was typed.
#[test]
fn a_completion_is_accepted_at_every_cursor_that_typed_the_word() {
    let mut ed = open("|.a\n|.b\n");
    press(&mut ed, "iget_th");
    ed.apply(EditorCommand::Completion(CompletionEdit::Show(Some((0, 0)))));
    ed.apply(EditorCommand::Completion(CompletionEdit::Row(Some("get_thing".into()))));
    assert!(ed.completion().is_some());
    let cmds: Vec<_> = typed("<ret>").into_iter().flat_map(|k| ed.handle_key(k)).collect();
    assert_eq!(cmds, [EditorCommand::CallLisp("(lsp-complete-accept)".into())]);
    assert_eq!(text(&ed), "get_th.a\nget_th.b\n");
    ed.apply(EditorCommand::ReplaceBefore { len: 6, text: "get_thing".into() });
    assert_eq!(show(&ed), "get_thing|.a\nget_thing|.b\n");
    press(&mut ed, "()<esc>");
    assert_eq!(text(&ed), "get_thing().a\nget_thing().b\n");
    // Not where something else is in front of the cursor.
    let mut ed = open("ab|\nxb|\nb|\nab|");
    ed.apply(EditorCommand::SetMode(Mode::Insert));
    ed.apply(EditorCommand::Cursors(Cursors::Set(vec![2, 5, 7, 10])));
    ed.apply(EditorCommand::ReplaceBefore { len: 2, text: "Q".into() });
    assert_eq!(show(&ed), "Q|\nxb|\nb|\nQ|");
}

// --- what is seen --------------------------------------------------------------

#[test]
fn the_view_follows_the_lead_and_the_mode_line_counts_them() {
    let body = "x\n".repeat(100);
    let mut ed = fresh(&body);
    ed.view.viewport_lines = 10;
    ed.apply(EditorCommand::Cursors(Cursors::Set(vec![0, 180])));
    press(&mut ed, "l");
    assert_eq!(ed.view.scroll, 0);
    ed.apply(EditorCommand::Cursors(Cursors::Set(vec![180, 0])));
    assert!(ed.view.scroll > 80, "{}", ed.view.scroll);
    let before = ed.view.scroll;
    press(&mut ed, "rz<C-e>");
    assert_eq!(ed.view.scroll, before + 1, "the view moved once");
    assert!(text(&ed).starts_with("z\n"));
    let mode = modeline::Spec {
        template: "%m".into(),
        face: modeline::Face::Mode,
        bold: true,
        filled: true,
        ..Default::default()
    };
    ed.modeline.push(false, mode);
    let strip = |ed: &Editor| -> String {
        let (left, _) = modeline::segments(ed, &ed.buffer, true);
        left.iter().map(|s| s.text.as_str()).collect()
    };
    assert!(strip(&ed).contains("NORMAL ×2"), "{}", strip(&ed));
    press(&mut ed, "<esc>");
    assert!(strip(&ed).contains("NORMAL") && !strip(&ed).contains('×'));
}

#[test]
fn a_document_of_ones_has_a_limit_and_says_so() {
    let mut ed = open(&format!("|1 {}", "1 ".repeat(5000)));
    press(&mut ed, "<M-D>");
    assert_eq!((ed.cursors().len(), ed.mode), (1, Mode::Visual));
    assert_eq!(ed.status, "too many places for a cursor on each");
}

// --- the property ------------------------------------------------------------

/// N cursors on N separate, identical lines do exactly what one cursor does on
/// each line in turn — the definition of the feature, tried on a few hundred
/// random strings of commands.
///
/// Every line gets spare ones under it, so a command that takes in the next line
/// has one to take and no string of them reaches the next cursor's. Half of them
/// say something, because backwards `db` goes a word at a time and `iw` on an
/// indent takes every blank line above. The single cursor starts each line with an editor of
/// its own, as a cursor has registers and a `.` of its own, and goes bottom to
/// top so that a line's edits do not move the lines still to do.
#[test]
fn several_cursors_do_what_one_does_on_each_line_in_turn() {
    const COMMANDS: &[&str] = &[
        "x", "3x", "X", "dw", "d2w", "db", "d$", "d0", "dd", "D", "dt(", "df,", "diw", "daw",
        "di(", "da(", "di\"", "cwnew<esc>", "ciwZ<esc>", "ci(q<esc>", "ccall<esc>", "Cend<esc>",
        "s_<esc>", "Sab<esc>", "A!<esc>", "I> <esc>", "ix<ret>y<esc>", "iab<bs>c<esc>",
        "a<ret><esc>", "ox<esc>", "Ox<esc>", "o{<ret>x<esc>", "Rxyz<esc>", "~", "3~", "rZ", "J",
        "gJ", ">>", "<lt><lt>", "w", "2w", "e", "b", "W", "$", "0", "^", "fa", "t(", ";", ",",
        "3l", "h", "%", "yyp", "yyP", "yiwP", "ywwP", "xp", "p", "P", "3p", "viwd", "viwy$p",
        "ve~", "v$d", "Vd", "Vyp", "V>", "viwp", "vec-<esc>", "vlrx", "vi(d", "viwoy", "ve<esc>gvd",
        "guw", "gUiw", "g~$", "<C-a>", "3<C-x>", ".", "2.", "\"_dw", "i<M-bs><esc>",
        "i<delete><esc>", "i<left>q<right>r<esc>", "i<tab><esc>", "vwd", "<C-v>lld",
        "<C-v>lIz<esc>",
    ];
    const LINE: &str = "  let foo_a = call(a, \"b c\"); // x 41, y";
    const BLOCK: usize = 16;
    const N: usize = 4;
    let doc = format!("{LINE}\n  spare {{ (a)\n{}{}", "\n".repeat(6), "the end of it\n".repeat(8)).repeat(N);
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for round in 0..600 {
        let keys: String = (0..1 + random(5)).map(|_| COMMANDS[random(COMMANDS.len())]).collect();
        let col = random(LINE.len());
        let width = |s: &str| s.chars().count();

        let mut one = doc.clone();
        let mut ends = Vec::new();
        for i in (0..N).rev() {
            let mut ed = fresh(&one);
            let at = ed.buffer.line_start(i * BLOCK) + col;
            ed.apply(EditorCommand::MoveTo(at));
            press(&mut ed, &keys);
            let grown = width(&text(&ed)) as isize - width(&one) as isize;
            ends.iter_mut().for_each(|e| *e += grown);
            ends.push(ed.buffer.cursor as isize);
            one = text(&ed);
        }
        ends.sort_unstable();
        ends.dedup(); // the same place is the same cursor

        let mut ed = fresh(&doc);
        let at = (0..N).map(|i| ed.buffer.line_start(i * BLOCK) + col).collect();
        ed.apply(EditorCommand::Cursors(Cursors::Set(at)));
        for key in typed(&keys) {
            // An operator that was called off takes the insert it was glued to
            // with it, and leaves an `<esc>` that means "one cursor".
            if key != Key::Esc || ed.mode != Mode::Normal || !ed.pending_hint().is_empty() {
                feed(&mut ed, &[key]);
            }
        }
        assert_eq!(text(&ed), one, "round {round}: {keys:?} from column {col}");
        let mut at: Vec<isize> = ed.cursors().into_iter().map(|p| p as isize).collect();
        at.sort_unstable();
        assert_eq!(at, ends, "round {round}: cursors after {keys:?} from column {col}");

        // And all of it can be taken back.
        if ed.mode != Mode::Normal {
            press(&mut ed, "<esc>");
        }
        while ed.status != "already at oldest change" {
            press(&mut ed, "u");
        }
        assert_eq!(text(&ed), doc, "round {round}: undoing {keys:?}");
    }
}

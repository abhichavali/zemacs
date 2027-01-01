//! The vim grammar as vim users know it — counts, operators, text objects,
//! registers, ex ranges — each test a sequence of keys and the text it
//! leaves. Its own module, with its own helpers, since before the split.

use crate::tests::{feed, fresh};
use crate::*;

fn keys(s: &str) -> Vec<Key> {
    s.chars().map(Key::Char).collect()
}

/// Type `s`, then Esc — one insert session, spelled the way a test reads.
fn run(text: &str, s: &str) -> Editor {
    let mut ed = fresh(text);
    feed(&mut ed, &keys(s));
    ed
}

fn text(ed: &Editor) -> String {
    ed.buffer.text.to_string()
}

/// A rope counts the empty string after a trailing newline as a line, and
/// every file has one. Everything that reaches for "the last line" was
/// landing on a row with no text in it.
#[test]
fn the_last_line_is_the_last_line_with_text_on_it() {
    let mut ed = fresh("one\ntwo\nthree\n");
    feed(&mut ed, &keys("G"));
    assert_eq!(ed.buffer.cursor_line_col(), (2, 0), "G lands on `three`");
    // ...and `j` cannot walk off the end onto it either.
    let mut ed = fresh("one\ntwo\n");
    feed(&mut ed, &keys("jjjj"));
    assert_eq!(ed.buffer.cursor_line_col(), (1, 0));
    // A file that really does end without a newline keeps its last line.
    let mut ed = fresh("one\ntwo");
    feed(&mut ed, &keys("G"));
    assert_eq!(ed.buffer.cursor_line_col(), (1, 0));
}

/// `dd` on the last line took the file's trailing newline with it, so a
/// file that ended properly stopped doing so the first time you deleted its
/// last line.
#[test]
fn dd_on_the_last_line_keeps_the_trailing_newline() {
    assert_eq!(text(&run("one\ntwo\nthree\n", "jjdd")), "one\ntwo\n");
    // ...and a file with no trailing newline still loses the line before's,
    // rather than leaving the blank line `dd` was asked to remove.
    assert_eq!(text(&run("one\ntwo\nthree", "jjdd")), "one\ntwo");
    assert_eq!(text(&run("one\ntwo\n", "dd")), "two\n");
}

/// vim leaves point on the first non-blank of the line that moved up.
#[test]
fn a_linewise_delete_lands_on_the_first_non_blank() {
    let ed = run("a\n    indented\nc\n", "dd");
    assert_eq!(text(&ed), "    indented\nc\n");
    assert_eq!(ed.buffer.cursor_line_col(), (0, 4));
}

/// `o` and `O` carry the line's indent — vim's `autoindent`, which evil
/// leaves on and without which every open in indented code is followed by
/// retyping the indentation.
#[test]
fn o_and_capital_o_keep_the_indent() {
    let mut ed = fresh("fn main() {\n    body\n}\n");
    feed(&mut ed, &keys("joX"));
    assert_eq!(text(&ed), "fn main() {\n    body\n    X\n}\n");

    let mut ed = fresh("fn main() {\n    body\n}\n");
    feed(&mut ed, &keys("jOX"));
    assert_eq!(text(&ed), "fn main() {\n    X\n    body\n}\n");
}

/// `cw` behaves like `ce` — vim's one deliberate irregularity, and the one
/// everybody relies on without knowing its name.
#[test]
fn cw_does_not_eat_the_space_after_the_word() {
    assert_eq!(text(&run("one two three", "cw")), " two three");
    // On whitespace it really is `dw`: there the "word" is the run of
    // spaces, and there is nothing irregular to do.
    assert_eq!(text(&run("a   b", "lcw")), "ab");
}

/// `dw` on the last word of a line stops there rather than pulling the next
/// line up behind it.
#[test]
fn dw_does_not_cross_the_line_break() {
    assert_eq!(text(&run("one two\nthree\n", "wdw")), "one \nthree\n");
    // A count that legitimately spans words on one line still does.
    assert_eq!(text(&run("one two three\n", "d2w")), "three\n");
}

/// Text objects: the half of the grammar that names a range by what it *is*.
#[test]
fn text_objects_name_a_range_rather_than_a_destination() {
    // From anywhere in the word, not just its start.
    assert_eq!(text(&run("foo bar baz", "wldiw")), "foo  baz");
    // `aw` takes the trailing space with it, which is what joins the words.
    assert_eq!(text(&run("foo bar baz", "wldaw")), "foo baz");
    // Brackets, nested, from inside.
    assert_eq!(text(&run("f(a, g(b), c)", "fbdi(")), "f(a, g(), c)");
    assert_eq!(text(&run("f(a, g(b), c)", "fbda(")), "f(a, g, c)");
    // Point outside any inner pair walks out to the enclosing one.
    assert_eq!(text(&run("f(a, b)", "fadi(")), "f()");
    // Quotes pair from the start of the line, so `ci\"` works from either.
    assert_eq!(text(&run("x = \"hello\" + y", "fhdi\"")), "x = \"\" + y");
    assert_eq!(text(&run("x = \"hello\" + y", "fhda\"")), "x =  + y");
    // A paragraph is linewise.
    assert_eq!(text(&run("a\nb\n\nc\n", "dip")), "\nc\n");
}

/// ...and in visual mode the object *becomes* the selection.
#[test]
fn a_text_object_in_visual_mode_selects_it() {
    let mut ed = fresh("foo bar baz");
    feed(&mut ed, &keys("wvi w"[..2].chars().collect::<String>().as_str()));
    feed(&mut ed, &keys("iw"));
    assert_eq!(ed.selection(), Some((4, 7)), "`bar`");
    feed(&mut ed, &keys("d"));
    assert_eq!(text(&ed), "foo  baz");
}

/// `>` and `<` shift whole lines whatever the motion, because indentation
/// is a property of a line and there is nothing else they could mean.
#[test]
fn shift_operators_indent_whole_lines() {
    let mut ed = fresh("a\nb\nc\n");
    ed.settings.tab_width = 2;
    feed(&mut ed, &keys(">>"));
    assert_eq!(text(&ed), "  a\nb\nc\n");
    assert_eq!(ed.buffer.cursor_line_col(), (0, 2), "on the first non-blank");
    feed(&mut ed, &keys("<<"));
    assert_eq!(text(&ed), "a\nb\nc\n");
    // Over a motion, and over a selection.
    let mut ed = fresh("a\nb\nc\n");
    ed.settings.tab_width = 2;
    feed(&mut ed, &keys(">j"));
    assert_eq!(text(&ed), "  a\n  b\nc\n");
    let mut ed = fresh("a\nb\nc\n");
    ed.settings.tab_width = 2;
    feed(&mut ed, &keys("Vj>"));
    assert_eq!(text(&ed), "  a\n  b\nc\n");
    // A blank line is left alone rather than given trailing whitespace.
    let mut ed = fresh("a\n\nc\n");
    ed.settings.tab_width = 2;
    feed(&mut ed, &keys("Vjj>"));
    assert_eq!(text(&ed), "  a\n\n  c\n");
}

#[test]
fn case_operators_and_tilde() {
    assert_eq!(text(&run("hello world", "gUw")), "HELLO world");
    assert_eq!(text(&run("HELLO world", "guw")), "hello world");
    assert_eq!(text(&run("Hello", "g~~")), "hELLO");
    // `~` flips the character under point and steps over it.
    let ed = run("abc", "~");
    assert_eq!(text(&ed), "Abc");
    assert_eq!(ed.buffer.cursor, 1);
    // ...and over a selection, `u`/`U`/`~` are the single-key spellings.
    assert_eq!(text(&run("hello", "vllU")), "HELlo");
}

/// WORD motions: whitespace-delimited, so `foo.bar` is one of them.
#[test]
fn a_word_and_a_big_word_are_two_vocabularies() {
    assert_eq!(text(&run("foo.bar baz", "dW")), "baz");
    assert_eq!(text(&run("foo.bar baz", "dw")), ".bar baz");
    // `ge` is backwards to the end of the previous word — not, as it was,
    // the end of the buffer.
    let mut ed = fresh("one two three");
    feed(&mut ed, &keys("$"));
    feed(&mut ed, &keys("ge"));
    assert_eq!(ed.buffer.cursor, 6, "the `o` of `two`");
}

/// The matcher `%` and the paren highlight both ask.
#[test]
fn matching_bracket_answers_from_either_end_and_from_just_past_a_closer() {
    let b = crate::Buffer::from_str("f(a, g(b), c)");
    assert_eq!(b.matching_bracket(1), Some(12), "the outer pair, forwards");
    assert_eq!(b.matching_bracket(12), Some(1), "and backwards");
    assert_eq!(b.matching_bracket(6), Some(8), "nesting is counted");
    // Just *past* a closer, which is where point sits the instant you
    // finish typing one — the case the highlight exists for.
    assert_eq!(b.matching_bracket(9), Some(6));
    // ...but not just past an opener: there is nothing to answer about yet.
    assert_eq!(b.matching_bracket(7), None);
    // Unbalanced is None rather than a guess.
    assert_eq!(crate::Buffer::from_str("(a").matching_bracket(0), None);
    assert_eq!(crate::Buffer::from_str("abc").matching_bracket(1), None);
}

#[test]
fn percent_jumps_between_the_brackets() {
    let mut ed = fresh("if (a && b) {\n}\n");
    feed(&mut ed, &keys("f("));
    feed(&mut ed, &keys("%"));
    assert_eq!(ed.buffer.cursor, 10, "the closing paren");
    feed(&mut ed, &keys("%"));
    assert_eq!(ed.buffer.cursor, 3, "and back");
    // With an operator it is inclusive, so the pair goes with it.
    assert_eq!(text(&run("f(a, b) rest", "ld%")), "f rest");
}

#[test]
fn semicolon_repeats_the_last_find() {
    let mut ed = fresh("a.b.c.d");
    feed(&mut ed, &keys("f."));
    assert_eq!(ed.buffer.cursor, 1);
    feed(&mut ed, &keys(";"));
    assert_eq!(ed.buffer.cursor, 3);
    feed(&mut ed, &keys(","));
    assert_eq!(ed.buffer.cursor, 1, "`,` is the same find turned over");
}

#[test]
fn s_and_capital_s_and_x() {
    assert_eq!(text(&run("abcd", "sZ")), "Zbcd");
    assert_eq!(text(&run("  abc\nd\n", "SZ")), "Z\nd\n");
    // `X` deletes backwards and stops at the line start.
    assert_eq!(text(&run("ab\ncd\n", "jlX")), "ab\nd\n");
    assert_eq!(text(&run("ab\ncd\n", "jXX")), "ab\ncd\n");
}

/// `.` repeats the last change, insert session and all.
#[test]
fn dot_repeats_the_last_change() {
    // An operator with a motion.
    let mut ed = fresh("one two three four");
    feed(&mut ed, &keys("dw"));
    assert_eq!(text(&ed), "two three four");
    feed(&mut ed, &keys("."));
    assert_eq!(text(&ed), "three four");

    // ...and one that opened an insert session: the typing is part of it.
    let mut ed = fresh("aaa bbb ccc");
    feed(&mut ed, &keys("ciwX"));
    feed(&mut ed, &[Key::Esc]);
    assert_eq!(text(&ed), "X bbb ccc");
    feed(&mut ed, &keys("w."));
    assert_eq!(text(&ed), "X X ccc");

    // A motion is not a change, so `.` after one still repeats the edit.
    feed(&mut ed, &keys("w"));
    feed(&mut ed, &keys("."));
    assert_eq!(text(&ed), "X X X");
}

#[test]
fn gv_puts_the_last_selection_back() {
    let mut ed = fresh("hello world");
    feed(&mut ed, &keys("vll"));
    feed(&mut ed, &[Key::Esc]);
    feed(&mut ed, &keys("gv"));
    assert!(ed.mode.is_visual());
    assert_eq!(ed.selection(), Some((0, 3)));
}

#[test]
fn visual_o_swaps_the_ends_and_r_replaces_the_selection() {
    let mut ed = fresh("abcdef");
    feed(&mut ed, &keys("lllvl"));
    assert_eq!(ed.selection(), Some((3, 5)));
    feed(&mut ed, &keys("o"));
    assert_eq!(ed.buffer.cursor, 3, "point is on the other end now");

    let mut ed = fresh("abc\ndef\n");
    feed(&mut ed, &keys("vjl"));
    feed(&mut ed, &keys("rz"));
    assert_eq!(text(&ed), "zzz\nzzf\n", "newlines survive");
}

#[test]
fn star_searches_for_the_word_under_the_cursor() {
    let mut ed = fresh("foo bar\nfoobar\nfoo\n");
    feed(&mut ed, &keys("*"));
    // Not `foobar`: the pattern is anchored on word boundaries.
    assert_eq!(ed.buffer.cursor_line_col(), (2, 0));
}

#[test]
fn line_and_screen_motions() {
    // `|` is a column, counting from 1.
    let mut ed = fresh("abcdef\n");
    feed(&mut ed, &keys("4|"));
    assert_eq!(ed.buffer.cursor, 3);
    // `+` and `-` are linewise and land on the first non-blank.
    let mut ed = fresh("a\n    b\nc\n");
    feed(&mut ed, &keys("+"));
    assert_eq!(ed.buffer.cursor_line_col(), (1, 4));
    feed(&mut ed, &keys("-"));
    assert_eq!(ed.buffer.cursor_line_col(), (0, 0));
    // `H`/`L` are about the window, so they read what is drawn.
    let mut ed = fresh("1\n2\n3\n4\n5\n6\n7\n8\n");
    ed.view.viewport_lines = 4;
    ed.view.scroll = 2;
    feed(&mut ed, &keys("H"));
    assert_eq!(ed.buffer.cursor_line_col(), (2, 0));
    feed(&mut ed, &keys("L"));
    assert_eq!(ed.buffer.cursor_line_col(), (5, 0));
}

/// `C-x C-s` has to reach `save-file` while you are typing, so Insert mode
/// has to hold a sequence whose first key was never going to be text.
#[test]
fn a_control_prefixed_sequence_works_in_insert_mode() {
    let mut ed = fresh("");
    ed.keymap
        .insert((Mode::Insert, "C-x C-s".into()), "save-file".into());
    feed(&mut ed, &keys("i"));
    assert_eq!(ed.mode, Mode::Insert);
    // `C-x` alone types nothing and waits.
    for cmd in ed.handle_key(Key::Ctrl('x')) {
        ed.apply(cmd);
    }
    assert_eq!(text(&ed), "", "the prefix is not text");
    let out = ed.handle_key(Key::Ctrl('s'));
    assert!(
        out.iter().any(|c| matches!(c, EditorCommand::CallLisp(s) if s.contains("save-file"))),
        "{out:?}"
    );
    // ...and a letter still types itself rather than starting a sequence.
    feed(&mut ed, &keys("z"));
    assert_eq!(text(&ed), "z");
}

/// A question typed into a page is one line with nothing after it, and `cc` there left
/// its last letter behind.
#[test]
fn cc_clears_a_last_line_that_has_no_newline() {
    for (was, now) in [("next one", ""), ("a\nnext one", "a\n"), ("next one\n", "\n")] {
        let mut ed = fresh(was);
        feed(&mut ed, &keys("Gcc"));
        assert_eq!(text(&ed), now, "{was:?}");
        assert_eq!(ed.mode, Mode::Insert);
    }
}

/// What a page says on its buttons works in the box that is typed in: a minor mode's
/// `C-c` keys are live in Insert, before Insert's own `C-c`. Its other keys are not, and
/// nor are the major mode's.
#[test]
fn a_minor_modes_control_c_keys_work_while_typing() {
    let mut ed = fresh("");
    ed.keymap.insert((Mode::Insert, "C-c".into()), "insert-does".into());
    for (mode, keys) in [("chat", "C-c C-c"), ("chat", "<ret>"), ("text-mode", "C-c C-c")] {
        ed.mode_keymap.insert((mode.into(), keys.into()), format!("{mode}-does"));
    }
    ed.buffer.major_mode = "text-mode".into();
    let called = |out: Vec<EditorCommand>, name: &str| {
        out.iter().any(|c| matches!(c, EditorCommand::CallLisp(s) if s.contains(name)))
    };
    feed(&mut ed, &keys("i"));
    assert!(called(ed.handle_key(Key::Ctrl('c')), "insert-does"), "the major mode's wait for Normal");

    ed.buffer.minor_modes.push("chat".into());
    assert!(ed.handle_key(Key::Ctrl('c')).is_empty(), "the rest of it is waited for");
    assert!(called(ed.handle_key(Key::Ctrl('c')), "chat-does"));
    assert_eq!(ed.mode, Mode::Insert);
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(text(&ed), "\n", "and Enter is a new line");
}

/// `C-a`/`C-x`, which is the one edit nobody remembers is a vim feature
/// until the day they are renumbering a list.
#[test]
fn ctrl_a_and_ctrl_x_step_the_number_under_the_cursor() {
    let mut ed = fresh("x = 41\n");
    feed(&mut ed, &[Key::Ctrl('a')]);
    assert_eq!(text(&ed), "x = 42\n", "the next number on the line, not the first");
    assert_eq!(ed.buffer.cursor, 5, "point lands on the last digit");
    feed(&mut ed, &[Key::Ctrl('x')]);
    assert_eq!(text(&ed), "x = 41\n");
    // A count.
    let mut ed = fresh("7");
    feed(&mut ed, &keys("10"));
    feed(&mut ed, &[Key::Ctrl('a')]);
    assert_eq!(text(&ed), "17");
    // The `-` is the number's sign, not a subtraction.
    let mut ed = fresh("a -1 b");
    feed(&mut ed, &[Key::Ctrl('x')]);
    assert_eq!(text(&ed), "a -2 b");
    // Leading zeroes are a width, and are kept.
    let mut ed = fresh("v009");
    feed(&mut ed, &[Key::Ctrl('a')]);
    assert_eq!(text(&ed), "v010");
    // Hex, from the `0` and from inside the digits alike.
    let mut ed = fresh("0x0f");
    feed(&mut ed, &[Key::Ctrl('a')]);
    assert_eq!(text(&ed), "0x10");
    let mut ed = fresh("0xff");
    feed(&mut ed, &keys("$"));
    feed(&mut ed, &[Key::Ctrl('a')]);
    assert_eq!(text(&ed), "0x100");
    // A line with no number says so rather than editing something else.
    let mut ed = fresh("no digits here");
    feed(&mut ed, &[Key::Ctrl('a')]);
    assert_eq!(text(&ed), "no digits here");
    assert!(ed.status.contains("no number"), "{}", ed.status);
}

/// `R` overwrites until Esc, and stops at the end of the line rather than
/// eating the newline and pulling the next line up.
#[test]
fn capital_r_overwrites_rather_than_inserting() {
    let mut ed = fresh("abcdef\nghi\n");
    feed(&mut ed, &keys("Rxyz"));
    assert_eq!(text(&ed), "xyzdef\nghi\n");
    feed(&mut ed, &[Key::Esc]);
    // ...and Esc puts the grammar back, so the next `x` deletes.
    feed(&mut ed, &keys("x"));
    assert_eq!(text(&ed), "xydef\nghi\n");
    // At the end of a line there is nothing left to replace.
    let mut ed = fresh("ab\ncd\n");
    feed(&mut ed, &keys("$R123"));
    assert_eq!(text(&ed), "a123\ncd\n");
}

/// `C-w` is vim's window prefix. It used to *be* "next window", which is
/// now one key longer and everything else is reachable.
#[test]
fn ctrl_w_is_the_window_prefix() {
    let mut ed = fresh("a\n");
    // The prefix alone waits rather than doing anything.
    assert!(ed.handle_key(Key::Ctrl('w')).is_empty());
    let out = ed.handle_key(Key::Char('v'));
    assert!(
        matches!(out.first(), Some(EditorCommand::SplitWindow(frame::Split::Columns))),
        "{out:?}"
    );
    for (key, want) in [
        (Key::Char('s'), frame::Split::Rows),
        (Key::Char('v'), frame::Split::Columns),
    ] {
        ed.handle_key(Key::Ctrl('w'));
        let out = ed.handle_key(key);
        assert!(matches!(out.first(), Some(EditorCommand::SplitWindow(s)) if *s == want));
    }
    ed.handle_key(Key::Ctrl('w'));
    assert!(matches!(
        ed.handle_key(Key::Ctrl('w')).first(),
        Some(EditorCommand::FocusNextWindow)
    ));
    ed.handle_key(Key::Ctrl('w'));
    assert!(matches!(
        ed.handle_key(Key::Char('c')).first(),
        Some(EditorCommand::CloseWindow)
    ));
    // Small letters move the focus and capitals the window, with a count of steps
    // where there are steps; a key that means nothing here does nothing.
    use frame::Arrange::*;
    for (keys, want) in [
        ("h", Some(Focus((-1, 0)))),
        ("L", Some(Dock((1, 0)))),
        ("U", Some(Dock((1, -1)))),
        (">", Some(Size(1, 0))),
        ("=", Some(Balance)),
        ("m", Some(Full)),
        ("g", None),
    ] {
        ed.handle_key(Key::Ctrl('w'));
        let out = ed.handle_key(Key::Char(keys.chars().next().unwrap()));
        assert_eq!(out.first(), want.map(EditorCommand::Arrange).as_ref(), "C-w {keys}");
    }
    for key in [Key::Char('5'), Key::Ctrl('w')] {
        ed.handle_key(key);
    }
    assert_eq!(ed.handle_key(Key::ShiftLeft), [EditorCommand::Arrange(Nudge(-5, 0))]);
}

/// Ex ranges: the half of `:` that was `%` or nothing.
#[test]
fn ex_ranges_name_lines_numbers_marks_and_offsets() {
    let ex = |ed: &mut Editor, line: &str| {
        for cmd in ed.ex_command(line) {
            ed.apply(cmd);
        }
    };
    let mut ed = fresh("a\nb\nc\nd\ne\n");
    ex(&mut ed, "2,3d");
    assert_eq!(text(&ed), "a\nd\ne\n");
    // `$` is the last line, `.` the current one, and `+n` walks off either.
    let mut ed = fresh("a\nb\nc\nd\ne\n");
    ex(&mut ed, ".,+1d");
    assert_eq!(text(&ed), "c\nd\ne\n");
    let mut ed = fresh("a\nb\nc\nd\ne\n");
    ex(&mut ed, "4,$d");
    assert_eq!(text(&ed), "a\nb\nc\n");
    // A bare number is "go there".
    let mut ed = fresh("a\nb\nc\nd\n");
    ex(&mut ed, "3");
    assert_eq!(ed.buffer.cursor_line_col(), (2, 0));
    // A mark can name an end of the range.
    let mut ed = fresh("a\nb\nc\nd\n");
    feed(&mut ed, &keys("jma"));
    feed(&mut ed, &keys("jj"));
    ex(&mut ed, "'a,.d");
    assert_eq!(text(&ed), "a\n");
    // ...and `%` still means all of it.
    let mut ed = fresh("a\nb\n");
    ex(&mut ed, "%d");
    assert_eq!(text(&ed), "");
}

/// The line verbs — `:d`, `:y`, `:m`, `:t` — and `:normal`.
#[test]
fn ex_line_verbs_move_copy_and_run_keys() {
    let ex = |ed: &mut Editor, line: &str| {
        for cmd in ed.ex_command(line) {
            ed.apply(cmd);
        }
    };
    // `:y` fills the register without touching the text.
    let mut ed = fresh("one\ntwo\nthree\n");
    ex(&mut ed, "2y");
    assert_eq!(text(&ed), "one\ntwo\nthree\n");
    assert_eq!(ed.register().0, "two\n");
    // `:m` moves the range to after the address; `:m0` is the top.
    let mut ed = fresh("a\nb\nc\n");
    ex(&mut ed, "3m0");
    assert_eq!(text(&ed), "c\na\nb\n");
    let mut ed = fresh("a\nb\nc\n");
    ex(&mut ed, "1m$");
    assert_eq!(text(&ed), "b\nc\na\n");
    // `:t` leaves the original where it was.
    let mut ed = fresh("a\nb\n");
    ex(&mut ed, "1t$");
    assert_eq!(text(&ed), "a\nb\na\n");
    // `:normal` runs keys, once per line of the range.
    let mut ed = fresh("a\nb\nc\n");
    ex(&mut ed, "1,3normal A;");
    assert_eq!(text(&ed), "a;\nb;\nc;\n");
}

/// `:g` and `:v`, which is the one ex command worth the whole parser.
#[test]
fn global_runs_a_command_on_every_matching_line() {
    let ex = |ed: &mut Editor, line: &str| {
        for cmd in ed.ex_command(line) {
            ed.apply(cmd);
        }
    };
    let mut ed = fresh("keep\ndrop me\nkeep\ndrop me too\n");
    ex(&mut ed, "g/drop/d");
    assert_eq!(text(&ed), "keep\nkeep\n");
    // `:v` is the complement.
    let mut ed = fresh("keep\ndrop\nkeep\n");
    ex(&mut ed, "v/keep/d");
    assert_eq!(text(&ed), "keep\nkeep\n");
    // A command other than `d`, and one that is itself a substitute.
    let mut ed = fresh("a1\nb2\na3\n");
    ex(&mut ed, "g/a/s/[0-9]/X/");
    assert_eq!(text(&ed), "aX\nb2\naX\n");
    // ...and `:g/x/normal`, which is the idiom the two exist for together.
    let mut ed = fresh("a\nbb\na\n");
    ex(&mut ed, "g/a/normal A!");
    assert_eq!(text(&ed), "a!\nbb\na!\n");
    // `:vsplit` is not a `:v`.
    let mut ed = fresh("a\n");
    assert!(matches!(
        ed.ex_command("vsplit").first(),
        Some(EditorCommand::SplitWindow(_))
    ));
}

/// The registers vim fills for you, and the two that are not registers at
/// all: the black hole and the read-only ones.
#[test]
fn numbered_and_special_registers_hold_what_vim_says_they_do() {
    // `"0` is the last yank and survives a delete, which is the whole
    // reason anyone learns it exists.
    let mut ed = fresh("yanked\ndeleted\nrest\n");
    feed(&mut ed, &keys("yyjdd"));
    assert_eq!(ed.register().0, "deleted\n");
    feed(&mut ed, &keys("\"0p"));
    assert_eq!(text(&ed), "yanked\nrest\nyanked\n");
    // `"1` is the last linewise delete, and older ones shift down.
    let mut ed = fresh("one\ntwo\nthree\n");
    feed(&mut ed, &keys("dddd"));
    feed(&mut ed, &keys("\"1P"));
    assert_eq!(text(&ed), "two\nthree\n");
    feed(&mut ed, &keys("\"2P"));
    assert_eq!(text(&ed), "one\ntwo\nthree\n");
    // `"_` swallows: nothing is left in any register, `""` included.
    let mut ed = fresh("keep\ngone\n");
    feed(&mut ed, &keys("yyj\"_dd"));
    assert_eq!(text(&ed), "keep\n");
    assert_eq!(ed.register().0, "keep\n", "the black hole left `\"\"` alone");
    // The read-only ones come from where they already live.
    let mut ed = fresh("");
    ed.last_search = "hunted".into();
    feed(&mut ed, &keys("i"));
    feed(&mut ed, &keys("typed"));
    feed(&mut ed, &[Key::Esc]);
    feed(&mut ed, &keys("\"/p"));
    assert!(text(&ed).contains("hunted"), "{}", text(&ed));
    feed(&mut ed, &keys("\".p"));
    assert!(text(&ed).contains("typed"), "{}", text(&ed));
    // `"+` and `"*` are the unnamed register, because the unnamed register
    // *is* the system clipboard here.
    let mut ed = fresh("word\nelse\n");
    feed(&mut ed, &keys("\"+yyj\"*p"));
    assert_eq!(text(&ed), "word\nelse\nword\n");
    // ...and `"_p` pastes nothing, since nothing is what a black hole has.
    feed(&mut ed, &keys("\"_p"));
    assert_eq!(text(&ed), "word\nelse\nword\n");
}

/// A block insert types once and lands on every line — the whole reason
/// anyone reaches for `C-v`.
#[test]
fn a_block_insert_types_on_every_line_it_covers() {
    let mut ed = fresh("aaa\nbbb\nccc\n");
    feed(&mut ed, &[Key::Ctrl('v')]);
    feed(&mut ed, &keys("jj"));
    feed(&mut ed, &keys("I"));
    assert_eq!(ed.mode, Mode::Insert);
    feed(&mut ed, &keys("X"));
    feed(&mut ed, &[Key::Esc]);
    assert_eq!(text(&ed), "Xaaa\nXbbb\nXccc\n");
    // `A` appends at the block's right edge instead.
    let mut ed = fresh("aaa\nbbb\n");
    feed(&mut ed, &[Key::Ctrl('v')]);
    feed(&mut ed, &keys("jlA;"));
    feed(&mut ed, &[Key::Esc]);
    assert_eq!(text(&ed), "aa;a\nbb;b\n");
}

/// A search is a motion, so an operator can take one — and the jump list
/// is what brings you back afterwards.
#[test]
fn search_is_a_motion_and_jumps_are_undoable() {
    let mut ed = fresh("alpha beta gamma\n");
    ed.last_search = "gamma".into();
    feed(&mut ed, &keys("dn"));
    assert_eq!(text(&ed), "gamma\n");
    // ...and `d/pat` too, which means the operator has to outlive the
    // prompt the pattern is typed into.
    let mut ed = fresh("alpha beta gamma\n");
    feed(&mut ed, &keys("d/gamma"));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(text(&ed), "gamma\n");
    // An abandoned one takes its operator with it.
    let mut ed = fresh("alpha beta\n");
    feed(&mut ed, &keys("d/beta"));
    feed(&mut ed, &[Key::Esc]);
    feed(&mut ed, &keys("x"));
    assert_eq!(text(&ed), "lpha beta\n");
    // `C-o` goes back where the jump started, `C-i` forward again.
    let mut ed = fresh("1\n2\n3\n4\n5\n6\n7\n8\n");
    feed(&mut ed, &keys("jj"));
    assert_eq!(ed.buffer.cursor_line_col(), (2, 0));
    feed(&mut ed, &keys("G"));
    assert_eq!(ed.buffer.cursor_line_col(), (7, 0));
    feed(&mut ed, &[Key::Ctrl('o')]);
    assert_eq!(ed.buffer.cursor_line_col(), (2, 0), "back where `G` began");
    feed(&mut ed, &[Key::Ctrl('i')]);
    assert_eq!(ed.buffer.cursor_line_col(), (7, 0), "and forward again");
    // `` `` `` bounces between the two.
    feed(&mut ed, &keys("``"));
    assert_eq!(ed.buffer.cursor_line_col(), (2, 0));
    feed(&mut ed, &keys("``"));
    assert_eq!(ed.buffer.cursor_line_col(), (7, 0));
}

/// Marks nobody sets by hand: the last change, the last insert, and the
/// ends of the last selection.
#[test]
fn the_marks_vim_writes_itself() {
    // `` `. `` is where the last change started.
    let mut ed = fresh("one\ntwo\nthree\n");
    feed(&mut ed, &keys("jdd"));
    feed(&mut ed, &keys("G"));
    feed(&mut ed, &keys("`."));
    assert_eq!(ed.buffer.cursor_line_col(), (1, 0));
    // `` `[ `` and `` `] `` bracket the last yank.
    let mut ed = fresh("hello world\n");
    feed(&mut ed, &keys("wyw"));
    feed(&mut ed, &keys("0`]"));
    assert_eq!(ed.buffer.cursor, 10, "the last character yanked");
    // `gi` goes back to where the last insert ended, still inserting.
    let mut ed = fresh("abc\nxyz\n");
    feed(&mut ed, &keys("A!"));
    feed(&mut ed, &[Key::Esc]);
    feed(&mut ed, &keys("G0"));
    feed(&mut ed, &keys("gi"));
    assert_eq!(ed.mode, Mode::Insert);
    feed(&mut ed, &keys("?"));
    assert_eq!(text(&ed), "abc!?\nxyz\n");
    // `'<`/`'>` name the last selection, which is what `:'<,'>` reads.
    let mut ed = fresh("a\nb\nc\nd\n");
    feed(&mut ed, &keys("jVj"));
    feed(&mut ed, &[Key::Esc]);
    feed(&mut ed, &keys("gg"));
    feed(&mut ed, &keys("'>"));
    assert_eq!(ed.buffer.cursor_line_col(), (2, 0));
}

/// Sentences: `(`, `)` and the `is`/`as` objects.
#[test]
fn sentences_are_a_motion_and_an_object() {
    let mut ed = fresh("One two. Three four. Five six.\n");
    feed(&mut ed, &keys(")"));
    assert_eq!(ed.buffer.cursor, 9, "the `T` of `Three`");
    feed(&mut ed, &keys(")"));
    assert_eq!(ed.buffer.cursor, 21);
    feed(&mut ed, &keys("("));
    assert_eq!(ed.buffer.cursor, 9);
    // `dis` leaves the space, `das` closes it up.
    assert_eq!(
        text(&run("One two. Three four. Five six.\n", ")dis")),
        "One two.  Five six.\n"
    );
    assert_eq!(
        text(&run("One two. Three four. Five six.\n", ")das")),
        "One two. Five six.\n"
    );
}

/// `it`/`at`, which needs a scanner and not a bracket match.
#[test]
fn tag_objects_pair_by_name_rather_than_by_nesting() {
    assert_eq!(
        text(&run("<a><b>text</b></a>", "fedit")),
        "<a><b></b></a>"
    );
    assert_eq!(text(&run("<a><b>text</b></a>", "fedat")), "<a></a>");
    // An attribute holding a `>` does not end the tag early.
    assert_eq!(
        text(&run("<p title=\"a>b\">hi</p>", "fhdit")),
        "<p title=\"a>b\"></p>"
    );
    // A self-closing tag is not an opener waiting to be matched.
    assert_eq!(text(&run("<d>a<br/>b</d>", "fadit")), "<d></d>");
}

/// `gJ`, a counted paste, and the scroll keys.
#[test]
fn join_paste_and_scroll_take_their_counts() {
    // `gJ` joins without putting a space at the seam.
    assert_eq!(text(&run("foo\n  bar\n", "gJ")), "foo  bar\n");
    assert_eq!(text(&run("foo\n  bar\n", "J")), "foo bar\n");
    // `3p` pastes three times.
    assert_eq!(text(&run("ab", "yl3p")), "aaaab");
    // `C-f` and `C-b` move a screenful, less the two lines of overlap.
    let mut ed = fresh("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n");
    ed.view.viewport_lines = 4;
    feed(&mut ed, &[Key::Ctrl('f')]);
    assert_eq!(ed.buffer.cursor_line_col(), (2, 0));
    feed(&mut ed, &[Key::Ctrl('b')]);
    assert_eq!(ed.buffer.cursor_line_col(), (0, 0));
    // `C-e` scrolls the view and drags point only when it has to.
    let mut ed = fresh("1\n2\n3\n4\n5\n6\n7\n8\n");
    ed.view.viewport_lines = 4;
    feed(&mut ed, &keys("jj"));
    feed(&mut ed, &[Key::Ctrl('e')]);
    assert_eq!(ed.view.scroll, 1);
    assert_eq!(ed.buffer.cursor_line_col(), (2, 0), "still on screen, so it stays");
    feed(&mut ed, &[Key::Ctrl('e')]);
    assert_eq!(ed.buffer.cursor_line_col(), (2, 0));
    feed(&mut ed, &[Key::Ctrl('e')]);
    assert_eq!(ed.buffer.cursor_line_col(), (3, 0), "the view left it behind");
}

/// `gq` re-wraps to the fill column, paragraph by paragraph.
#[test]
fn gq_rewraps_paragraphs_to_the_fill_column() {
    let mut ed = fresh("aaa bbb ccc ddd eee\n\nsecond\n");
    ed.settings.text_width = 7;
    feed(&mut ed, &keys("gqip"));
    assert_eq!(text(&ed), "aaa bbb\nccc ddd\neee\n\nsecond\n");
    // A short paragraph that already fits is joined back up rather than
    // left as it was.
    let mut ed = fresh("aa\nbb\n");
    ed.settings.text_width = 20;
    feed(&mut ed, &keys("gqG"));
    assert_eq!(text(&ed), "aa bb\n");
    // The indent of the first line carries onto every line it makes.
    let mut ed = fresh("    one two three four\n");
    ed.settings.text_width = 12;
    feed(&mut ed, &keys("gqq"));
    assert_eq!(text(&ed), "    one two\n    three\n    four\n");
}

/// `[[` and `]]` walk top-level forms, which in a file of Lisp is what the
/// left margin means.
#[test]
fn section_motions_walk_the_left_margin() {
    let mut ed = fresh("(defun a ()\n  1)\n\n(defun b ()\n  2)\n");
    feed(&mut ed, &keys("]]"));
    assert_eq!(ed.buffer.cursor_line_col(), (3, 0));
    feed(&mut ed, &keys("[["));
    assert_eq!(ed.buffer.cursor_line_col(), (0, 0));
}

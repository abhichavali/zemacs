//! Editing in the grammar: operators and motions, Insert and Visual (block
//! too), undo, paste, indentation, scrolling, folds and wrapped lines,
//! read-only buffers, registers, macros and marks.

use super::*;

#[test]
fn dw_deletes_a_word() {
    let mut ed = fresh("hello world");
    feed(&mut ed, &keys("dw"));
    assert_eq!(ed.buffer.text.to_string(), "world");
}

#[test]
fn count_multiplies_motion() {
    let mut ed = fresh("one two three four");
    feed(&mut ed, &keys("3w"));
    assert_eq!(ed.buffer.cursor, 14);
}

#[test]
fn d2w_deletes_two_words() {
    let mut ed = fresh("one two three");
    feed(&mut ed, &keys("d2w"));
    assert_eq!(ed.buffer.text.to_string(), "three");
}

#[test]
fn dd_deletes_the_line() {
    let mut ed = fresh("aaa\nbbb\nccc");
    feed(&mut ed, &keys("jdd"));
    assert_eq!(ed.buffer.text.to_string(), "aaa\nccc");
}

#[test]
fn yy_then_p_duplicates_a_line() {
    let mut ed = fresh("aaa\nbbb");
    feed(&mut ed, &keys("yyp"));
    assert_eq!(ed.buffer.text.to_string(), "aaa\naaa\nbbb");
}

#[test]
fn gg_and_goto_line_jump() {
    let mut ed = fresh("a\nb\nc\nd");
    feed(&mut ed, &keys("G"));
    assert_eq!(ed.buffer.cursor_line_col().0, 3);
    feed(&mut ed, &keys("gg"));
    assert_eq!(ed.buffer.cursor_line_col().0, 0);
    feed(&mut ed, &keys("2G"));
    assert_eq!(ed.buffer.cursor_line_col().0, 1);
}

#[test]
fn dollar_and_zero() {
    let mut ed = fresh("hello");
    feed(&mut ed, &keys("$"));
    assert_eq!(ed.buffer.cursor_line_col().1, 4);
    feed(&mut ed, &keys("0"));
    assert_eq!(ed.buffer.cursor_line_col().1, 0);
}

#[test]
fn find_char_moves_to_it() {
    let mut ed = fresh("alpha beta");
    feed(&mut ed, &keys("fb"));
    assert_eq!(ed.buffer.cursor, 6);
}

#[test]
fn o_opens_a_line_below() {
    let mut ed = fresh("aaa\nbbb");
    feed(&mut ed, &keys("ox"));
    assert_eq!(ed.buffer.text.to_string(), "aaa\nx\nbbb");
    assert_eq!(ed.mode, Mode::Insert);
}

#[test]
fn r_replaces_one_char() {
    let mut ed = fresh("cat");
    feed(&mut ed, &keys("rb"));
    assert_eq!(ed.buffer.text.to_string(), "bat");
}

#[test]
fn visual_d_deletes_selection() {
    let mut ed = fresh("abcdef");
    feed(&mut ed, &keys("vlld"));
    assert_eq!(ed.buffer.text.to_string(), "def");
    assert_eq!(ed.mode, Mode::Normal);
}

#[test]
fn visual_p_pastes_over_the_selection() {
    // Yank a word, select another, paste: the selection is *replaced*. It
    // used to be inserted beside the text it was aimed at, which left both.
    let mut ed = fresh("alpha beta");
    feed(&mut ed, &keys("yew"));
    feed(&mut ed, &keys("vep"));
    assert_eq!(ed.buffer.text.to_string(), "alpha alpha");
    assert_eq!(ed.mode, Mode::Normal);

    // ...and the register still holds what was yanked, not what was
    // replaced, so the next paste puts the same text down again. This is
    // where vim differs, deliberately: see `paste_over_selection`.
    feed(&mut ed, &keys("0vep"));
    assert_eq!(ed.buffer.text.to_string(), "alpha alpha");
}

#[test]
fn visual_line_p_replaces_whole_lines() {
    let mut ed = fresh("aaa\nbbb\nccc\n");
    feed(&mut ed, &keys("yyj"));
    feed(&mut ed, &keys("Vp"));
    assert_eq!(ed.buffer.text.to_string(), "aaa\naaa\nccc\n");
    assert_eq!(ed.mode, Mode::Normal);
}

#[test]
fn visual_line_d_deletes_whole_lines() {
    let mut ed = fresh("aaa\nbbb\nccc");
    feed(&mut ed, &keys("Vjd"));
    assert_eq!(ed.buffer.text.to_string(), "ccc");
}

/// Esc takes the echo area down, which is what makes a report you can
/// dismiss — `:!` answers there now. The log keeps what was *said*, so the
/// clear must not land in it as a blank line.
#[test]
fn esc_clears_the_status_without_logging_the_clear() {
    let mut ed = fresh("a\n");
    ed.apply(EditorCommand::Message("42 files".into()));
    assert_eq!(ed.status, "42 files");

    feed(&mut ed, &[Key::Esc]);
    assert_eq!(ed.status, "");
    assert_eq!(ed.messages, vec!["42 files".to_string()]);
}

/// The other half: the grammar reaching a listing must not let you into a
/// mode where every keystroke is refused.
#[test]
fn insert_is_refused_in_a_generated_buffer() {
    let mut ed = fresh("a\nb\n");
    ed.show_special(crate::BufferKind::Dired, "a\nb\n");
    let before = ed.mode;
    let cmds = ed.handle_key(Key::Char('i'));
    assert_eq!(ed.mode, before, "`i` must not enter Insert in dired");
    assert!(
        !cmds
            .iter()
            .any(|c| matches!(c, EditorCommand::SetMode(Mode::Insert))),
        "got {cmds:#?}"
    );
}

// --- regressions found by review -------------------------------------

#[test]
fn undo_after_open_does_not_resurrect_the_previous_buffer() {
    let mut ed = fresh("FIRST\n");
    ed.load("SECOND\n", Some("/tmp/b.rs".into()), None);
    feed(&mut ed, &keys("u"));
    assert_eq!(ed.buffer.text.to_string(), "SECOND\n");
}

#[test]
fn undo_reverses_one_insert_session() {
    let mut ed = fresh("hello");
    feed(&mut ed, &[Key::Char('i'), Key::Char('X'), Key::Char('Y'), Key::Esc]);
    assert_eq!(ed.buffer.text.to_string(), "XYhello");
    feed(&mut ed, &keys("u"));
    assert_eq!(ed.buffer.text.to_string(), "hello");
}

#[test]
fn r_on_a_blank_line_does_nothing() {
    let mut ed = fresh("aaa\n\nbbb");
    feed(&mut ed, &keys("jrX"));
    assert_eq!(ed.buffer.text.to_string(), "aaa\n\nbbb");
    let mut empty = fresh("");
    feed(&mut empty, &keys("rZ"));
    assert_eq!(empty.buffer.text.to_string(), "");
}

#[test]
fn counted_j_joins_that_many_lines() {
    let mut ed = fresh("aaa\nbbb\nccc\nddd");
    feed(&mut ed, &keys("3J"));
    assert_eq!(ed.buffer.text.to_string(), "aaa bbb ccc\nddd");
    let mut two = fresh("aaa\n   bbb");
    feed(&mut two, &keys("J"));
    assert_eq!(two.buffer.text.to_string(), "aaa bbb");
}

#[test]
fn linewise_paste_on_the_last_line_opens_a_line() {
    let mut ed = fresh("aaa\nbbb");
    feed(&mut ed, &keys("yyjp"));
    assert_eq!(ed.buffer.text.to_string(), "aaa\nbbb\naaa");
}

#[test]
fn deleting_a_blank_line_char_keeps_the_register() {
    let mut ed = fresh("aaa\n\nbbb");
    feed(&mut ed, &keys("yyjxp"));
    assert_eq!(ed.buffer.text.to_string(), "aaa\n\naaa\nbbb");
}

#[test]
fn dd_on_the_last_line_leaves_no_phantom() {
    let mut ed = fresh("aaa\nbbb\nccc");
    feed(&mut ed, &keys("Gdd"));
    assert_eq!(ed.buffer.text.to_string(), "aaa\nbbb");
}

/// With `scroll-past-end` off, which is what this has always tested: the
/// pane must stay full of document, so a file shorter than the window
/// cannot scroll at all. `C-d` writes `scroll` without clamping, so this is
/// really a test of the backstop at the end of `ensure_cursor_visible`.
#[test]
fn scroll_never_walks_a_short_file_off_screen() {
    let mut ed = fresh("a\nb\nc\nd\ne");
    ed.settings.scroll_past_end = false;
    ed.view.viewport_lines = 33;
    feed(&mut ed, &[Key::Ctrl('d')]);
    assert_eq!(ed.view.scroll, 0);
}

/// And with it on, `C-d` may empty the pane — but only down to the last
/// *real* line, and point comes with it rather than being left behind or
/// pushed onto the rope's phantom trailing line.
#[test]
fn scroll_past_end_lets_c_d_walk_a_short_file_up_to_its_last_line() {
    let mut ed = fresh("a\nb\nc\nd\ne\n");
    ed.view.viewport_lines = 33;
    feed(&mut ed, &[Key::Ctrl('d')]);
    assert_eq!(ed.view.scroll, ed.buffer.last_line());
    assert_eq!(ed.buffer.cursor_line_col().0, ed.buffer.last_line());
}

/// Enter carries the line's indentation to the line it opens, and one step
/// further when that line opened a block.
///
/// `o` and `O` already carried the indent and Enter carried nothing, so the
/// same gesture written two ways produced two different lines. All three go
/// through `indent_after` now.
#[test]
fn a_newline_lands_where_the_line_above_it_started() {
    let mut ed = fresh("    already indented\n");
    ed.apply(EditorCommand::SetMode(Mode::Insert));
    ed.apply(EditorCommand::MoveTo(ed.buffer.line_end(0)));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.text.to_string(), "    already indented\n    \n");
    // ...and point is after the indent, not before it.
    assert_eq!(ed.buffer.cursor, ed.buffer.len_chars() - 1);

    // With nothing claimed, a colon is just a colon.
    let mut ed = fresh("if x:\n");
    ed.apply(EditorCommand::SetMode(Mode::Insert));
    ed.apply(EditorCommand::MoveTo(ed.buffer.line_end(0)));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.text.to_string(), "if x:\n\n");
}

#[test]
fn a_line_that_opens_a_block_indents_the_next_one() {
    let mut ed = fresh("if x:\n");
    ed.settings.indent_openers = vec![":".into()];
    ed.settings.tab_width = 4;
    ed.apply(EditorCommand::SetMode(Mode::Insert));
    ed.apply(EditorCommand::MoveTo(ed.buffer.line_end(0)));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.text.to_string(), "if x:\n    \n");

    // It stacks on what was already there, which is what makes a nested
    // block land in the right place.
    ed.apply(EditorCommand::InsertText("while y:".into()));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.text.to_string(), "if x:\n    while y:\n        \n");

    // Trailing whitespace does not hide the opener — a `{` you left a space
    // after still opens a block.
    let mut ed = fresh("fn main() {   \n");
    ed.settings.indent_openers = vec!["{".into()];
    ed.settings.tab_width = 2;
    ed.apply(EditorCommand::SetMode(Mode::Insert));
    ed.apply(EditorCommand::MoveTo(ed.buffer.line_end(0)));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.text.to_string(), "fn main() {   \n  \n");
}

/// Splitting a line in the middle is not opening a block under it, so the
/// tail keeps the column it would have kept anywhere else. Emacs'
/// `electric-indent` draws the line in the same place.
#[test]
fn a_newline_in_the_middle_of_a_line_indents_nothing() {
    let mut ed = fresh("    foo(bar)\n");
    ed.settings.indent_openers = vec!["(".into()];
    ed.apply(EditorCommand::SetMode(Mode::Insert));
    // Between `foo(` and `bar)`.
    ed.apply(EditorCommand::MoveTo(8));
    feed(&mut ed, &[Key::Enter]);
    assert_eq!(ed.buffer.text.to_string(), "    foo(\nbar)\n");
}

/// `o` opens below and takes the step; `O` opens *above* and must not — the
/// line it copies from is the one it is about to sit on top of.
#[test]
fn o_takes_the_step_and_shift_o_does_not() {
    let mut ed = fresh("if x:\n    body\n");
    ed.settings.indent_openers = vec![":".into()];
    ed.settings.tab_width = 4;
    feed(&mut ed, &keys("o"));
    assert_eq!(ed.buffer.text.to_string(), "if x:\n    \n    body\n");

    let mut ed = fresh("if x:\n    body\n");
    ed.settings.indent_openers = vec![":".into()];
    ed.settings.tab_width = 4;
    feed(&mut ed, &keys("O"));
    assert_eq!(ed.buffer.text.to_string(), "\nif x:\n    body\n");
}

#[test]
fn a_long_count_does_not_overflow() {
    let mut ed = fresh("abc");
    feed(&mut ed, &keys("99999999999999999999999j"));
    assert_eq!(ed.buffer.cursor_line_col().0, 0);
}

#[test]
fn mouse_scroll_moves_the_view_not_the_cursor() {
    let text: String = (0..100).map(|i| format!("line{i}\n")).collect();
    let mut ed = fresh(&text);
    ed.view.viewport_lines = 10;
    // The old clamp, pinned deliberately: `scroll-past-end` moves only the
    // *limit*, and every other property of a wheel notch — the view moving,
    // the cursor being dragged no further than it must — has to be
    // identical either way. The past-the-end limit is tested below.
    ed.settings.scroll_past_end = false;

    // cursor stays put while it is still on screen
    ed.apply(EditorCommand::ScrollLines(3));
    assert_eq!(ed.view.scroll, 3);
    assert_eq!(ed.buffer.cursor_line_col().0, 3);

    ed.apply(EditorCommand::ScrollLines(20));
    assert_eq!(ed.view.scroll, 23);
    // dragged along only as far as staying on screen requires
    assert_eq!(ed.buffer.cursor_line_col().0, 23);

    // and it clamps at both ends
    ed.apply(EditorCommand::ScrollLines(-1000));
    assert_eq!(ed.view.scroll, 0);
    ed.apply(EditorCommand::ScrollLines(10_000));
    assert_eq!(ed.view.scroll, ed.buffer.len_lines() - 10);
}

#[test]
fn scrolling_a_file_shorter_than_the_window_does_nothing() {
    let mut ed = fresh("a\nb\nc");
    ed.settings.scroll_past_end = false;
    ed.view.viewport_lines = 40;
    ed.apply(EditorCommand::ScrollLines(5));
    assert_eq!(ed.view.scroll, 0);
}

/// The feature, in the units it is defined in: the wheel stops with the
/// last line on the *top* row and the rest of the pane empty, which is
/// vim's `~` filler and Emacs' end of buffer.
///
/// Three separate hazards in one test because they are one gesture:
/// the limit, point staying inside the document, and the buffer being
/// untouched — nothing is inserted to make the empty rows, which is the
/// whole point of moving a clamp instead of the text.
#[test]
fn scroll_past_end_stops_with_the_last_line_on_the_top_row() {
    let text: String = (0..100).map(|i| format!("line{i}\n")).collect();
    let mut ed = fresh(&text);
    ed.view.viewport_lines = 10;
    ed.apply(EditorCommand::ScrollLines(10_000));

    assert_eq!(ed.view.scroll, ed.buffer.last_line());
    // `len_lines() - 1` is the empty string after the trailing newline. The
    // clamp naming it would drag point onto a line `G` refuses to visit.
    assert_eq!(ed.view.scroll, ed.buffer.len_lines() - 2);
    assert_eq!(ed.buffer.cursor_line_col().0, ed.buffer.last_line());
    assert!(ed.buffer.cursor < ed.buffer.len_chars());
    assert_eq!(ed.buffer.text.to_string(), text);
}

/// Turning it off does not merely stop new scrolling: it puts a view that
/// is already out past the end back where the old rule would have it, on
/// the spot, because the writer runs through `apply` like everything else.
#[test]
fn turning_scroll_past_end_off_pulls_the_view_back() {
    let text: String = (0..100).map(|i| format!("line{i}\n")).collect();
    let mut ed = fresh(&text);
    ed.view.viewport_lines = 10;
    ed.apply(EditorCommand::ScrollLines(10_000));
    assert_eq!(ed.view.scroll, ed.buffer.last_line());

    ed.apply(EditorCommand::Set { name: "scroll-past-end".into(), value: "nil".into() });
    assert_eq!(ed.view.scroll, ed.buffer.len_lines() - 10);
    ed.apply(EditorCommand::ScrollLines(10_000));
    assert_eq!(ed.view.scroll, ed.buffer.len_lines() - 10);
}

/// A listing is not a document, so there is no past the end of one — the
/// same instinct that takes the gutter off a generated buffer.
#[test]
fn a_generated_buffer_keeps_the_old_clamp() {
    let text: String = (0..100).map(|i| format!("line{i}\n")).collect();
    let mut ed = fresh(&text);
    ed.buffer.kind = BufferKind::Dired;
    ed.view.viewport_lines = 10;
    ed.apply(EditorCommand::ScrollLines(10_000));
    assert_eq!(ed.view.scroll, ed.buffer.len_lines() - 10);
}

#[test]
fn vertical_motions_keep_the_column() {
    // Regression: `j` and `k` targeted the line *start*, so every vertical
    // motion silently snapped the cursor to column 0.
    let mut ed = fresh("abcdef\nghijkl\nmnopqr");
    feed(&mut ed, &keys("lll"));
    assert_eq!(ed.buffer.cursor_line_col(), (0, 3));
    feed(&mut ed, &keys("j"));
    assert_eq!(ed.buffer.cursor_line_col(), (1, 3));
    feed(&mut ed, &keys("j"));
    assert_eq!(ed.buffer.cursor_line_col(), (2, 3));
    feed(&mut ed, &keys("kk"));
    assert_eq!(ed.buffer.cursor_line_col(), (0, 3));

    // a short line clamps to its end rather than overshooting...
    let mut short = fresh("abcdef\nxy\nabcdef");
    feed(&mut short, &keys("llllj"));
    assert_eq!(short.buffer.cursor_line_col(), (1, 1));
    // ...and passing through it does not forget how far right we were
    feed(&mut short, &keys("j"));
    assert_eq!(short.buffer.cursor_line_col(), (2, 4));
    // any horizontal move sets a new column to hold
    feed(&mut short, &keys("hkk"));
    assert_eq!(short.buffer.cursor_line_col(), (0, 3));

    // and `dj` is still linewise — the column must not leak into the span
    let mut del = fresh("aaa\nbbb\nccc");
    feed(&mut del, &keys("ldj"));
    assert_eq!(del.buffer.text.to_string(), "ccc");
}

// --- folding ----------------------------------------------------------

/// `ed` with `[start, end)` folded, the way `(fold-region ...)` does it.
fn folded(ed: &mut Editor, start: usize, end: usize) {
    let id = ed.make_overlay(start, end);
    ed.apply(EditorCommand::Overlay(crate::OverlayEdit::Fold(id, true)));
}

/// A folded line does not occupy a row, and the *whole* consequence of that
/// for the command loop is that `j` must not land on one — a cursor on a row
/// the renderer skipped is a cursor nobody can see.
#[test]
fn j_and_k_step_over_a_folded_line() {
    // "* one\nbody\nmore\n* two", line starts 0, 6, 11, 16.
    let mut ed = fresh("* one\nbody\nmore\n* two");
    folded(&mut ed, 0, 15); // the heading's line stays; its body goes
    feed(&mut ed, &keys("j"));
    assert_eq!(ed.buffer.cursor_line_col(), (3, 0), "over both hidden lines");
    feed(&mut ed, &keys("k"));
    assert_eq!(ed.buffer.cursor_line_col(), (0, 0), "and back over them");
    // A count steps in visible lines, since that is what is on screen.
    let mut two = fresh("a\nb\nc\nd\ne");
    folded(&mut two, 0, 3); // hides "b"
    feed(&mut two, &keys("2j"));
    assert_eq!(two.buffer.cursor_line_col(), (3, 0));

    // A fold running to the end of the document leaves `j` where it is,
    // exactly as `j` on the last line already does.
    let mut tail = fresh("a\nb\nc");
    folded(&mut tail, 0, 5);
    feed(&mut tail, &keys("jjj"));
    assert_eq!(tail.buffer.cursor_line_col(), (0, 0));

    // `dj` over a closed fold takes the whole fold with it, which is vim's
    // answer too: the motion is linewise and its target is past the fold.
    let mut del = fresh("* one\nbody\nmore\n* two");
    folded(&mut del, 0, 15);
    feed(&mut del, &keys("dj"));
    assert_eq!(del.buffer.text.to_string(), "");
}

/// `o` on a closed fold opens a line after the whole fold, not inside it.
///
/// The bug was invisible in the worst way: `o` took `line_end` of the
/// cursor's line, which on a fold is the one line of it you can see, so the
/// new line went *into* the collapsed subtree and you were left typing on a
/// row the renderer does not draw.
#[test]
fn o_on_a_closed_fold_opens_below_the_whole_fold() {
    // "* one\nbody\nmore\n* two", line starts 0, 6, 11, 16.
    let mut ed = fresh("* one\nbody\nmore\n* two");
    folded(&mut ed, 0, 15);
    feed(&mut ed, &keys("o"));
    feed(&mut ed, &keys("X"));
    assert_eq!(
        ed.buffer.text.to_string(),
        "* one\nbody\nmore\nX\n* two",
        "the new line lands after `more`, the last line the fold hides"
    );

    // A fold running to the end of the document has no visible line below
    // it, so `o` opens at the very end rather than standing still.
    let mut tail = fresh("* one\nbody\nmore");
    folded(&mut tail, 0, 15);
    feed(&mut tail, &keys("o"));
    feed(&mut tail, &keys("X"));
    assert_eq!(tail.buffer.text.to_string(), "* one\nbody\nmore\nX");

    // Unfolded, `o` is exactly what it always was — the line after the one
    // point is on, not the line after the paragraph.
    let mut plain = fresh("* one\nbody\nmore");
    feed(&mut plain, &keys("o"));
    feed(&mut plain, &keys("X"));
    assert_eq!(plain.buffer.text.to_string(), "* one\nX\nbody\nmore");

    // `O` needs no fold handling and must not grow any: a fold's first line
    // is drawn, the cursor is on it, and above it is above the fold.
    let mut above = fresh("* one\nbody\nmore\n* two");
    folded(&mut above, 0, 15);
    feed(&mut above, &keys("O"));
    feed(&mut above, &keys("X"));
    assert_eq!(above.buffer.text.to_string(), "X\n* one\nbody\nmore\n* two");
}

/// The backstop behind the motion: whatever puts point inside a fold — a
/// fold made around it, an undo, a Lisp `goto-char` — it comes back out onto
/// the line that is still drawn.
#[test]
fn a_fold_made_around_point_puts_it_on_the_head_line() {
    let mut ed = fresh("* one\nbody\nmore\n* two");
    feed(&mut ed, &keys("jj"));
    assert_eq!(ed.buffer.cursor_line_col(), (2, 0));
    folded(&mut ed, 0, 15);
    // `apply` ran `clamp_cursor`, which is where the escape lives.
    assert_eq!(ed.buffer.cursor_line_col(), (0, 0));
}

// --- visual lines -----------------------------------------------------

/// A window ten cells wide with wrapping on, which is all it takes for core
/// to start counting rows instead of lines: `wrap_cols` is what the renderer
/// parks there every frame.
fn wrapped(text: &str, cols: usize) -> Editor {
    let mut ed = fresh(text);
    ed.settings.line_overflow = LineOverflow::Wrap;
    ed.view.wrap_cols = cols;
    ed
}

/// The config's `evil-next-visual-line`: `j` in the middle of a long line
/// lands on the row below, not on the next paragraph.
#[test]
fn j_and_k_move_by_visual_line_when_the_window_wraps() {
    // Line 0 is 25 cells, so in a 10-cell window it is three rows:
    // "0123456789" | "abcdefghij" | "ABCDE". Line 1 is one row.
    let mut ed = wrapped("0123456789abcdefghijABCDE\nzz", 10);
    feed(&mut ed, &keys("lll"));
    assert_eq!(ed.buffer.cursor_line_col(), (0, 3));
    // Same buffer line, one row down: character 13, not the line below.
    feed(&mut ed, &keys("j"));
    assert_eq!(ed.buffer.cursor_line_col(), (0, 13));
    feed(&mut ed, &keys("j"));
    assert_eq!(ed.buffer.cursor_line_col(), (0, 23));
    // Off the end of the last row and onto the next buffer line, which is
    // short — so the column clamps to it, and then the Normal-mode clamp
    // pulls it onto the last character rather than past it.
    feed(&mut ed, &keys("j"));
    assert_eq!(ed.buffer.cursor_line_col(), (1, 1));
    // Nothing below: `j` stops rather than wrapping or panicking.
    feed(&mut ed, &keys("jjj"));
    assert_eq!(ed.buffer.cursor_line_col(), (1, 1));
}

/// The whole point of a held column, in the unit visual motion works in: a
/// run down and back up through rows of different lengths must end on the
/// character it started on.
#[test]
fn a_run_down_and_back_up_through_a_wrapped_line_returns_to_the_same_character() {
    // Row layout in a 10-cell window:
    //   line 0: "0123456789" | "abcd"   (a short second row)
    //   line 1: "xy"                    (a short line)
    //   line 2: "0123456789" | "ABCDEFG"
    let mut ed = wrapped("0123456789abcd\nxy\n0123456789ABCDEFG", 10);
    feed(&mut ed, &keys("llllll")); // cell column 6 of row 0
    let start = ed.buffer.cursor;
    assert_eq!(ed.buffer.cursor_line_col(), (0, 6));

    // Down through a short row and a short line, both of which clamp...
    feed(&mut ed, &keys("j"));
    assert_eq!(ed.buffer.cursor_line_col(), (0, 13)); // last cell of "abcd"
    feed(&mut ed, &keys("j"));
    assert_eq!(ed.buffer.cursor_line_col(), (1, 1)); // last cell of "xy"
    feed(&mut ed, &keys("j"));
    assert_eq!(ed.buffer.cursor_line_col(), (2, 6)); // column 6 again
    feed(&mut ed, &keys("j"));
    assert_eq!(ed.buffer.cursor_line_col(), (2, 16));

    // ...and back up to exactly where it started.
    feed(&mut ed, &keys("kkkk"));
    assert_eq!(ed.buffer.cursor, start);

    // A horizontal key ends the run, so the next `j` holds the new column.
    feed(&mut ed, &keys("hj"));
    assert_eq!(ed.buffer.cursor_line_col(), (0, 13));
}

/// Wide characters and visual lines are the same arithmetic, so a run must
/// hold a *cell* column: two CJK characters are one row of four cells, and
/// holding the character column would drift left one column per row.
#[test]
fn a_visual_run_holds_cells_rather_than_characters() {
    // Four cells wide: "日本" is one full row, "abcd" is another.
    let mut ed = wrapped("日本語漢\nabcdefgh", 4);
    feed(&mut ed, &keys("l")); // on 本, cell column 2
    assert_eq!(ed.buffer.cursor_line_col(), (0, 1));
    feed(&mut ed, &keys("j"));
    assert_eq!(ed.buffer.cursor_line_col(), (0, 3), "row 2 of the same line");
    feed(&mut ed, &keys("j"));
    // Cell column 2 of "abcd" is 'c' — not character 2 of the CJK line.
    assert_eq!(ed.buffer.cursor_line_col(), (1, 2));
    feed(&mut ed, &keys("kk"));
    assert_eq!(ed.buffer.cursor_line_col(), (0, 1));
}

/// Truncation, and a window nothing has drawn yet, both mean one row per
/// line — so every existing motion is untouched, and so is every operator.
#[test]
fn buffer_lines_are_still_the_rule_without_wrapping() {
    let mut off = fresh("0123456789abcdefghij\nzz");
    off.view.wrap_cols = 10; // drawn...
    off.settings.line_overflow = LineOverflow::Truncate; // ...but truncating
    feed(&mut off, &keys("lllj"));
    assert_eq!(off.buffer.cursor_line_col(), (1, 1));

    let mut undrawn = fresh("0123456789abcdefghij\nzz");
    undrawn.settings.line_overflow = LineOverflow::Wrap; // never rendered
    feed(&mut undrawn, &keys("lllj"));
    assert_eq!(undrawn.buffer.cursor_line_col(), (1, 1));

    // And an operator keeps buffer-line semantics even where `j` alone
    // would move one row: `dj` is two whole lines, as in vim.
    let mut del = wrapped("0123456789abcd\nxy\nzz", 10);
    feed(&mut del, &keys("dj"));
    assert_eq!(del.buffer.text.to_string(), "zz");
}

#[test]
fn visual_block_selects_a_rectangle_not_a_span() {
    let mut ed = fresh("abcdef\nghijkl\nmnopqr");
    feed(&mut ed, &keys("l")); // column 1
    feed(&mut ed, &[Key::Ctrl('v')]);
    assert_eq!(ed.mode, Mode::VisualBlock);
    feed(&mut ed, &keys("ljj")); // columns 1..=2, lines 0..=2

    let ranges = ed.selection_ranges();
    assert_eq!(ranges.len(), 3, "one range per line");
    let text: Vec<String> = ranges
        .iter()
        .map(|&(s, e)| ed.buffer.slice_string(s, e))
        .collect();
    assert_eq!(text, ["bc", "hi", "no"]);
}

#[test]
fn visual_block_delete_removes_the_column() {
    let mut ed = fresh("abcdef\nghijkl\nmnopqr");
    feed(&mut ed, &keys("l"));
    feed(&mut ed, &[Key::Ctrl('v')]);
    feed(&mut ed, &keys("ljjd"));
    assert_eq!(ed.buffer.text.to_string(), "adef\ngjkl\nmpqr");
    assert_eq!(ed.mode, Mode::Normal);
}

#[test]
fn visual_block_yank_keeps_the_lines_separate() {
    let mut ed = fresh("abcdef\nghijkl");
    feed(&mut ed, &[Key::Ctrl('v')]);
    feed(&mut ed, &keys("ljy"));
    assert_eq!(ed.buffer.text.to_string(), "abcdef\nghijkl", "yank edits nothing");
    // paste it back at the end to prove what was captured
    feed(&mut ed, &keys("G$p"));
    assert!(ed.buffer.text.to_string().contains("ab\ngh"));
}

#[test]
fn a_block_skips_lines_too_short_to_reach_it() {
    // vim does not select a line that ends before the block's left edge.
    let mut ed = fresh("aaaaa\nbb\nccccc");
    feed(&mut ed, &keys("lll")); // column 3
    feed(&mut ed, &[Key::Ctrl('v')]);
    feed(&mut ed, &keys("jj"));
    let text: Vec<String> = ed
        .selection_ranges()
        .iter()
        .map(|&(s, e)| ed.buffer.slice_string(s, e))
        .collect();
    assert_eq!(text, ["a", "c"], "the short line contributes nothing");
}

#[test]
fn switching_visual_modes_keeps_the_anchor() {
    let mut ed = fresh("abcdef\nghijkl");
    feed(&mut ed, &keys("v"));
    feed(&mut ed, &keys("ll"));
    feed(&mut ed, &[Key::Ctrl('v')]); // reshape, do not restart
    assert_eq!(ed.mode, Mode::VisualBlock);
    let text: Vec<String> = ed
        .selection_ranges()
        .iter()
        .map(|&(s, e)| ed.buffer.slice_string(s, e))
        .collect();
    assert_eq!(text, ["abc"]);
}

#[test]
fn generated_buffers_refuse_edits() {
    for kind in [crate::BufferKind::Dashboard, crate::BufferKind::Magit] {
        let mut ed = fresh("");
        ed.show_special(kind, "Head:     main\nM src/lib.rs\n");
        let before = ed.buffer.text.to_string();

        // every route into the text is refused, including entering Insert
        feed(&mut ed, &[Key::Char('i'), Key::Char('X')]);
        feed(&mut ed, &keys("xdd"));
        feed(&mut ed, &keys("p"));
        ed.apply(EditorCommand::InsertText("nope".into()));
        ed.apply(EditorCommand::Undo);

        assert_eq!(ed.buffer.text.to_string(), before, "{kind:?} was edited");
        assert_ne!(ed.mode, Mode::Insert, "{kind:?} let us into Insert");
        assert!(ed.status.contains("read-only"), "{kind:?}: {}", ed.status);
        assert!(!ed.buffer.modified);
    }
}

#[test]
fn ordinary_buffers_are_still_editable() {
    let mut ed = fresh("hello");
    feed(&mut ed, &[Key::Char('i'), Key::Char('X')]);
    assert_eq!(ed.buffer.text.to_string(), "Xhello");
}

// --- registers, macros, marks ----------------------------------------

#[test]
fn a_named_register_keeps_its_own_text_and_uppercase_appends() {
    let mut ed = fresh("aaa\nbbb\nccc");
    feed(&mut ed, &keys("\"ayy")); // register a: "aaa\n"
    feed(&mut ed, &keys("j\"Ayy")); // uppercase appends: "aaa\nbbb\n"
    assert_eq!(&*ed.register, "bbb\n", "the unnamed one gets every yank too");

    feed(&mut ed, &keys("G\"ap"));
    assert_eq!(ed.buffer.text.to_string(), "aaa\nbbb\nccc\naaa\nbbb");
    // ...and pasting a *named* register does not disturb the unnamed one,
    // so the plain `p` that follows still pastes what was yanked last.
    assert_eq!(&*ed.register, "bbb\n");
    feed(&mut ed, &keys("p"));
    assert_eq!(ed.buffer.text.to_string(), "aaa\nbbb\nccc\naaa\nbbb\nbbb");
}

#[test]
fn a_named_register_survives_a_yank_into_another_one() {
    let mut ed = fresh("aaa\nbbb");
    feed(&mut ed, &keys("\"ayy")); // a: "aaa\n"
    feed(&mut ed, &keys("j\"byy")); // b: "bbb"
    feed(&mut ed, &keys("\"aP"));
    assert_eq!(ed.buffer.text.to_string(), "aaa\naaa\nbbb");
    // an empty register pastes nothing rather than the last yank
    let before = ed.buffer.text.to_string();
    feed(&mut ed, &keys("\"zp"));
    assert_eq!(ed.buffer.text.to_string(), before);
    assert!(ed.status.contains("register z is empty"));
}

#[test]
fn a_macro_records_keys_and_replays_the_decisions() {
    let mut ed = fresh("one two\nthree four\nfive six");
    // `qq dw j0 q` — kill the first word of a line and drop to the next.
    feed(&mut ed, &keys("qqdwj0q"));
    assert_eq!(ed.buffer.text.to_string(), "two\nthree four\nfive six");

    // The replay deletes *this* line's first word, not the one recorded —
    // which is the difference between recording keys and recording commands.
    feed(&mut ed, &keys("@q"));
    assert_eq!(ed.buffer.text.to_string(), "two\nfour\nfive six");
    // `@@` repeats it without naming the register again
    feed(&mut ed, &keys("@@"));
    assert_eq!(ed.buffer.text.to_string(), "two\nfour\nsix");
}

/// The recorder sits ahead of the prompt branch, so a macro can contain a
/// whole ex command. `q` typed *into* a prompt is a letter, not a stop key.
#[test]
fn a_macro_can_contain_an_ex_command() {
    let mut ed = fresh("foo\nfoo\nfoo\n");
    feed(&mut ed, &keys("qs"));
    feed(&mut ed, &[Key::Char(':')]);
    feed(&mut ed, &keys("s/foo/bar/"));
    feed(&mut ed, &[Key::Enter]);
    feed(&mut ed, &keys("jq"));
    assert_eq!(ed.buffer.text.to_string(), "bar\nfoo\nfoo\n");
    assert!(ed.prompt.is_none());

    feed(&mut ed, &keys("@s"));
    assert_eq!(ed.buffer.text.to_string(), "bar\nbar\nfoo\n");
}

#[test]
fn a_counted_replay_runs_the_macro_that_many_times() {
    let mut ed = fresh("abcdef");
    feed(&mut ed, &keys("qzxq")); // record a single `x`
    assert_eq!(ed.buffer.text.to_string(), "bcdef");
    feed(&mut ed, &keys("3@z"));
    assert_eq!(ed.buffer.text.to_string(), "ef");
}

/// The obvious way to write a macro that never ends, and it would be a
/// *stack* overflow rather than a hang — `@` re-enters `handle_key`.
#[test]
fn a_macro_that_replays_itself_stops_instead_of_overflowing() {
    let text = "x".repeat(60);
    let mut ed = fresh(&text);
    feed(&mut ed, &keys("qax@aq")); // record: delete a char, then run @a
    feed(&mut ed, &keys("@a"));

    assert_eq!(
        ed.buffer.len_chars(),
        // one delete per level, and the deepest level refuses instead of
        // recursing. The first `x` is the one typed while recording.
        text.len() - super::MACRO_DEPTH - 1,
    );
    assert!(
        ed.messages.iter().any(|m| m.contains("nested too deeply")),
        "and it says why it stopped: {:?}",
        ed.messages
    );
}

/// The point of building marks on markers rather than on offsets: `ma`
/// still names its character after the text above it changes length.
#[test]
fn a_mark_survives_an_edit_above_it() {
    let mut ed = fresh("alpha\nbeta\ngamma");
    feed(&mut ed, &keys("jjma"));
    assert_eq!(ed.buffer.cursor, 11);

    feed(&mut ed, &keys("ggdd")); // "alpha\n" goes, six characters above it
    feed(&mut ed, &[Key::Char('`'), Key::Char('a')]);
    assert_eq!(ed.buffer.cursor, 5);
    assert_eq!(ed.buffer.slice_string(5, 10), "gamma", "the same character");

    // `'a` is the line, not the position — vim's distinction between the
    // two keys, and the reason both exist.
    feed(&mut ed, &keys("$"));
    feed(&mut ed, &[Key::Char('\''), Key::Char('a')]);
    assert_eq!(ed.buffer.cursor_line_col(), (1, 0));

    // an unset mark says so rather than jumping somewhere arbitrary
    feed(&mut ed, &[Key::Char('`'), Key::Char('z')]);
    assert!(ed.status.contains("mark not set"));
}

/// A mark you can see. Setting one puts its letter in the gutter, and the
/// overlay that draws it is carried by the mark rather than worked out when
/// the gutter is drawn — so it moves with the text and cannot get out of
/// step with where `` `a `` actually goes.
#[test]
fn setting_a_mark_puts_its_letter_in_the_gutter() {
    let gutter = |ed: &Editor| -> Vec<(usize, String)> {
        ed.buffer
            .overlays()
            .iter()
            .filter_map(|o| o.gutter.clone().map(|g| (ed.buffer.line_of(o.start), g)))
            .collect()
    };

    let mut ed = fresh("alpha
beta
gamma");
    feed(&mut ed, &keys("jjma"));
    assert_eq!(gutter(&ed), vec![(2, "a".into())], "the line the mark is on");

    // It follows the text: deleting the line above moves the mark up, and
    // the letter with it, because both are anchored in the document rather
    // than at a line number.
    feed(&mut ed, &keys("ggdd"));
    assert_eq!(gutter(&ed), vec![(1, "a".into())]);

    // Moving the same mark elsewhere moves the letter — it does not leave
    // one behind on the old line.
    feed(&mut ed, &keys("ggma"));
    assert_eq!(gutter(&ed), vec![(0, "a".into())]);

    // ...and a second letter is a second mark, not a replacement.
    feed(&mut ed, &keys("jmb"));
    let mut marks = gutter(&ed);
    marks.sort();
    assert_eq!(marks, vec![(0, "a".into()), (1, "b".into())]);

    // Deleting the line a mark is on takes its letter with it: the overlay
    // is *on* that text, so there is no way to be left pointing at a line
    // that is no longer the one you marked.
    feed(&mut ed, &keys("dd"));
    assert_eq!(gutter(&ed), vec![(0, "a".into())]);

    // ...and the marks vim sets for *itself* draw nothing. `x` writes
    // `` `[ ``, `` `] `` and `` `. `` on the line it edits, and `<esc>` out
    // of Insert writes `` `^ ``; a gutter full of punctuation that moved
    // every time you typed would make the feature worse than not having it.
    feed(&mut ed, &keys("x"));
    feed(&mut ed, &keys("ix<esc>"));
    assert_eq!(gutter(&ed), vec![(0, "a".into())], "only marks you set draw");
}

#[test]
fn a_mark_is_a_motion_an_operator_can_take() {
    let mut ed = fresh("aaa\nbbb\nccc\nddd");
    feed(&mut ed, &keys("jjma")); // mark line 2
    feed(&mut ed, &keys("gg"));
    feed(&mut ed, &[Key::Char('d'), Key::Char('\''), Key::Char('a')]);
    assert_eq!(ed.buffer.text.to_string(), "ddd", "`d'a` is linewise");
}

/// A caption's `#+caption: ` is drawn as `Figure 1.`, and is no part of what is
/// being typed: the cursor does not go in it and no edit reaches into it.
#[test]
fn markup_that_is_drawn_as_something_else_is_left_alone_by_editing_its_line() {
    let after = |line: &str| {
        let mut ed = fresh("above\n#+caption: some words\nbelow");
        let ov = ed.make_overlay(6, 17);
        ed.apply(EditorCommand::Overlay(crate::OverlayEdit::Intangible(ov, crate::Intangible::Yes)));
        feed(&mut ed, &keys(line));
        (ed.buffer.text.to_string().lines().nth(1).unwrap().to_string(), ed.buffer.cursor)
    };
    assert_eq!(after("j").1, 17, "to the first letter there is to be on");
    assert_eq!(after("j0").1, 17);
    assert_eq!(after("jwhh").1, 20);
    assert_eq!(after("jccnew").0, "#+caption: new");
    assert_eq!(after("jwd0").0, "#+caption: words");
    assert_eq!(after("jwdb").0, "#+caption: words");
    assert_eq!(after("jIso ").0, "#+caption: so some words");
    // The line is still a line.
    assert_eq!(after("jdd").0, "below");

    let mut ed = fresh("#+caption: x");
    let ov = ed.make_overlay(0, 11);
    ed.apply(EditorCommand::Overlay(crate::OverlayEdit::Intangible(ov, crate::Intangible::Yes)));
    feed(&mut ed, &[Key::Char('i'), Key::Backspace, Key::MetaBackspace]);
    assert_eq!(ed.buffer.text.to_string(), "#+caption: x");
}

/// A reference is drawn as `(7)` and is one step and one deletion, whatever it is
/// spelled as. A table's padding is no step at all, from either side.
#[test]
fn a_drawn_reference_is_one_letter_to_the_cursor() {
    use crate::Intangible;
    let with = |text: &str, range: (usize, usize), kind: Intangible, line: &str| {
        let mut ed = fresh(text);
        let ov = ed.make_overlay(range.0, range.1);
        ed.apply(EditorCommand::Overlay(crate::OverlayEdit::Intangible(ov, kind)));
        feed(&mut ed, &keys(line));
        (ed.buffer.text.to_string(), ed.buffer.cursor)
    };
    let atom = |line| with("in \\ref{a} we", (3, 10), Intangible::Atom, line);
    assert_eq!(atom("lll").1, 3);
    assert_eq!(atom("llll").1, 10);
    assert_eq!(atom("$bbh").1, 2, "back over it, resting on its first letter");
    assert_eq!(atom("lllx").0, "in  we");
    assert_eq!(atom("wdw").0, "in  we");
    // Going into the middle of it from elsewhere is going to it.
    assert_eq!(atom("fe").1, 3);
    assert_eq!(atom("$Fe").1, 3);
    // At the end of a line there is nothing after it to step to.
    assert_eq!(with("a \\ref{a}", (2, 9), Intangible::Atom, "llllh").1, 1);

    let table = |line| with("ab   |   cd", (3, 9), Intangible::Yes, line);
    assert_eq!(table("lll").1, 9);
    assert_eq!(table("$hh").1, 2);

    // An empty cell, between the padding before it and the padding after it.
    let mut ed = fresh("|  |  |");
    for (from, to) in [(0, 2), (2, 5), (5, 7)] {
        let ov = ed.make_overlay(from, to);
        ed.apply(EditorCommand::Overlay(crate::OverlayEdit::Intangible(ov, Intangible::Yes)));
    }
    ed.apply(EditorCommand::SetMode(Mode::Insert));
    ed.apply(EditorCommand::MoveTo(0));
    assert_eq!(ed.buffer.cursor, 2);
    ed.apply(EditorCommand::MoveTo(5));
    assert_eq!(ed.buffer.cursor, 5);
    // What is typed there is not taken for a part of the padding behind it.
    feed(&mut ed, &keys("xy"));
    assert_eq!((ed.buffer.text.to_string().as_str(), ed.buffer.cursor), ("|  | xy |", 7));
}

/// A program that goes to a place and writes there means that place, drawn or not:
/// `org-schedule` puts a line in a drawer nobody can see. Only when it is done is
/// the cursor taken somewhere it can be seen.
#[test]
fn a_program_may_write_where_the_cursor_cannot_go() {
    use crate::{Hide, Intangible, OverlayEdit};
    let mut ed = fresh("#+title: T\n:DRAWER:\n:END:\ntext");
    let prefix = ed.make_overlay(0, 9);
    ed.apply(EditorCommand::Overlay(OverlayEdit::Intangible(prefix, Intangible::Yes)));
    let drawer = ed.make_overlay(11, 25);
    ed.apply(EditorCommand::Overlay(OverlayEdit::Hide(drawer, Hide::Yes)));
    ed.apply(EditorCommand::MoveTo(2));
    assert_eq!(ed.buffer.cursor, 9);

    ed.by_program = true;
    ed.apply(EditorCommand::MoveTo(20));
    ed.apply(EditorCommand::InsertText(":ID: 1\n".into()));
    ed.apply(EditorCommand::MoveTo(0));
    ed.apply(EditorCommand::InsertText("# x\n".into()));
    ed.apply(EditorCommand::MoveTo(5));
    ed.by_program = false;
    assert_eq!(ed.buffer.text.to_string(), "# x\n#+title: T\n:DRAWER:\n:ID: 1\n:END:\ntext");
    assert!(ed.is_unsettled());
    ed.settle_point();
    assert_eq!(ed.buffer.cursor, 13);
    assert!(!ed.is_unsettled());
}

/// Lists go on as they are typed, where the mode asks for it.
#[test]
fn a_list_continues_itself_while_typing() {
    let typed = |text: &str, line: &str, keys_: &[Key]| {
        let mut ed = fresh(text);
        ed.settings.continue_lists = true;
        feed(&mut ed, &keys(line));
        feed(&mut ed, keys_);
        feed(&mut ed, &[Key::Char('|')]);
        ed.buffer.text.to_string()
    };
    let enter = [Key::Enter];
    assert_eq!(typed("- one", "A", &enter), "- one\n- |");
    assert_eq!(typed("  + [X] one", "A", &enter), "  + [X] one\n  + [ ] |");
    // The ones after it are numbered on, and what is inside them is left alone.
    assert_eq!(
        typed("1. one\n2. two\n   - in\n3. three\n\ntext\n4. x", "A", &enter),
        "1. one\n2. |\n3. two\n   - in\n4. three\n\ntext\n4. x"
    );
    assert_eq!(typed("9) nine\n10) ten", "A", &enter), "9) nine\n10) |\n11) ten");
    // Broken in the middle, and at its front.
    assert_eq!(typed("- one two", "$bi", &enter), "- one \n- |two");
    assert_eq!(typed("- one", "0i", &enter), "\n|- one");
    // Enter in one with nothing in it is the end of the list, a level at a time.
    assert_eq!(typed("- one\n- ", "jA", &enter), "- one\n|");
    assert_eq!(typed("1. one\n   - ", "jA", &enter), "1. one\n2. |");
    assert_eq!(typed("- one", "A", &[Key::ShiftEnter]), "- one\n  |");
    // In and out.
    assert_eq!(typed("1. one\n2. two", "jA", &[Key::Tab]), "1. one\n   1. two|");
    assert_eq!(typed("- one\n- two", "jla", &[Key::Tab]), "- one\n  - |two");
    assert_eq!(typed("- one", "A", &[Key::BackTab]), "- one|");
    assert_eq!(typed("1. one\n   - two\n   - three", "GA", &[Key::BackTab]), "1. one\n   - two\n2. three|");
    // Backspace against the bullet takes the bullet.
    assert_eq!(typed("- one", "0lla", &[Key::Left, Key::Backspace]), "|one");
    // `o` too, and none of it in a paragraph or a heading.
    assert_eq!(typed("1. one", "o", &[]), "1. one\n2. |");
    assert_eq!(typed("* one", "A", &enter), "* one\n|");
    assert_eq!(typed("2026. That was the year", "A", &enter), "2026. That was the year\n|");
    assert_eq!(typed("-one", "A", &enter), "-one\n|");

    let mut ed = fresh("- one");
    feed(&mut ed, &[Key::Char('A'), Key::Enter, Key::Char('x')]);
    assert_eq!(ed.buffer.text.to_string(), "- one\nx", "and nowhere it was not asked for");
}

/// Under a caption is the file name of its figure, which is not drawn. A line opened
/// from anywhere in the caption goes after both, and splits neither.
#[test]
fn enter_in_a_caption_opens_a_line_after_the_figure() {
    use crate::{Hide, OverlayEdit};
    let mut ed = fresh("#+caption: a b\n[[file:x.png]]\nafter");
    ed.settings.continue_lists = true;
    let link = ed.make_overlay(15, 29);
    ed.apply(EditorCommand::Overlay(OverlayEdit::Hide(link, Hide::WithAbove)));
    feed(&mut ed, &keys("$i"));
    feed(&mut ed, &[Key::Enter, Key::Char('x')]);
    assert_eq!(ed.buffer.text.to_string(), "#+caption: a b\n[[file:x.png]]\n\nx\nafter");
}

/// The `#+end_` of a block is not drawn, so there is no line to go to under a block at
/// the end of a file. Enter twice leaves it, as it leaves a list.
#[test]
fn enter_on_an_empty_last_line_leaves_a_block() {
    let after = |name: &str| {
        let mut ed = fresh(&format!("#+begin_{name}\nwords\n#+end_{name}"));
        ed.settings.continue_lists = true;
        let from = ed.buffer.line_start(2);
        let ov = ed.make_overlay(from, from + 5);
        ed.apply(EditorCommand::Overlay(crate::OverlayEdit::Hide(ov, crate::Hide::Yes)));
        feed(&mut ed, &keys("jo"));
        feed(&mut ed, &[Key::Enter, Key::Char('x')]);
        ed.buffer.text.to_string()
    };
    assert_eq!(after("theorem"), "#+begin_theorem\nwords\n#+end_theorem\n\nx");
    assert_eq!(after("src"), "#+begin_src\nwords\n\nx\n#+end_src");
}

/// ...and so for whatever has a caption, drawn or spelled out.
#[test]
fn enter_in_a_caption_goes_past_what_it_is_the_caption_of() {
    let after = |under: &str| {
        let mut ed = fresh(&format!("#+caption: a\n{under}"));
        ed.settings.continue_lists = true;
        feed(&mut ed, &keys("A"));
        feed(&mut ed, &[Key::Enter, Key::Char('x')]);
        ed.buffer.text.to_string()
    };
    assert_eq!(after("#+name: t\n| 1 |\n| 2 |\nend"), "#+caption: a\n#+name: t\n| 1 |\n| 2 |\n\nx\nend");
    assert_eq!(after("[[file:none.png]]"), "#+caption: a\n[[file:none.png]]\n\nx");
    assert_eq!(after("#+begin_src c\nx;\n#+end_src"), "#+caption: a\n#+begin_src c\nx;\n#+end_src\n\nx");
    assert_eq!(after("words"), "#+caption: a\nx\nwords", "of nothing");
}

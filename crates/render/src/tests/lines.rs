//! Lines: highlight spans, wide characters, wrapping and truncation, the
//! viewport, the gutter, and what a pane or a terminal has room for.

use super::*;

#[test]
fn span_crossing_a_line_boundary_is_clipped_and_reused() {
    // One comment span covering "b\nc" in "ab\ncd", i.e. chars 1..4.
    let spans = [span(1, 4, HlKind::Comment)];
    let (next, runs) = spans_for_line(&spans, 0, 0, 2); // line "ab"
    assert_eq!(runs, vec![(1, 2, HlKind::Comment)]);
    // Must NOT be consumed: it still covers the next line.
    assert_eq!(next, 0);
    let (next, runs) = spans_for_line(&spans, next, 3, 5); // line "cd"
    assert_eq!(runs, vec![(0, 1, HlKind::Comment)]);
    assert_eq!(next, 0);
    // A line past its end finally retires it.
    let (next, runs) = spans_for_line(&spans, next, 6, 8);
    assert!(runs.is_empty());
    assert_eq!(next, 1);
}

#[test]
fn span_walk_is_monotonic_across_lines() {
    let spans = [
        span(0, 2, HlKind::Keyword),
        span(3, 5, HlKind::String),
        span(6, 9, HlKind::Number),
    ];
    let (next, runs) = spans_for_line(&spans, 0, 0, 5);
    assert_eq!(
        runs,
        vec![(0, 2, HlKind::Keyword), (3, 5, HlKind::String)]
    );
    assert_eq!(next, 0);
    let (next, runs) = spans_for_line(&spans, next, 6, 9);
    assert_eq!(runs, vec![(0, 3, HlKind::Number)]);
    assert_eq!(next, 2); // the first two are behind us
    assert!(spans_for_line(&spans, next, 20, 25).1.is_empty());
}

#[test]
fn empty_span_list_is_fine() {
    let (next, runs) = spans_for_line(&[], 0, 0, 10);
    assert_eq!(next, 0);
    assert!(runs.is_empty());
}

// --- wide characters --------------------------------------------------
//
// What a cell *is* belongs to `zemacs_core::display` and is tested there,
// because `j` and `k` read the same functions. These are the renderer's own
// consequences of it.

/// Emoji are the case that used to walk the cursor off the end of a line:
/// four of them are eight cells, not four, so the cursor on the third lands
/// on the second row of a four-column pane.
#[test]
fn the_cursor_follows_a_wide_character_across_a_wrap() {
    let cells = expand_line("😀😀😀😀", 4);
    assert_eq!(cells.len(), 8);
    let breaks = wrap_breaks(&cells, 4);
    assert_eq!(breaks.len(), 2);
    assert_eq!(
        cursor_pos(visual_col(&cells, 3), &breaks, cells.len(), 4),
        (1, 2)
    );
}

// --- line overflow ----------------------------------------------------

/// The glyphs a row shows, so a wrap can be asserted on what you'd read.
fn row_text(cells: &[(char, usize)], (s, e): (usize, usize)) -> String {
    cells[s..e].iter().map(|&(c, _)| c).collect()
}

/// `n` cells with no break opportunity in them, for the tests below that
/// are about *cells* rather than about words — where a row breaks is
/// `wrap_breaks`' own test, in `crates/core/src/display.rs`, and every case
/// here would only be restating it.
fn unbroken(n: usize) -> Vec<(char, usize)> {
    (0..n).map(|i| ('x', i)).collect()
}

/// `visible_lines` for `text` wrapped in a `cols`-wide, `rows`-tall pane —
/// the path the renderer actually takes, so a wrap measured in the wrong
/// unit shows up here rather than only in the helper it was measured with.
///
/// A cell one pixel wide throughout the tests below, which is what makes a
/// pixel width and a column count the same number and keeps every assertion
/// readable. A scaled line is the one place that matters — see
/// `a_scaled_line_is_wider_and_taller_by_whole_cells`, which uses a real
/// cell so the arithmetic has somewhere to go wrong.
fn wrapped_lines(text: &str, rows: usize, cols: usize) -> usize {
    let set = Settings {
        line_overflow: LineOverflow::Wrap,
        ..Settings::default()
    };
    let ed = Editor::new();
    visible_lines(pane_metrics(&ed, 1), &Buffer::from_str(text), (0, 0), rows, cols as i32, &set)
}

#[test]
fn an_unbreakable_line_still_wraps_into_whole_rows_of_the_panes_width() {
    let rows = |n: usize, w: usize| rows_of(&unbroken(n), w);
    // Narrower than the pane: one row, and it is the whole line.
    assert_eq!(rows(3, 4), vec![(0, 3)]);
    // Exactly the pane: still one row. A second, empty one would look like
    // a blank line in the file.
    assert_eq!(rows(4, 4), vec![(0, 4)]);
    // One over: the overflow gets a row of its own.
    assert_eq!(rows(5, 4), vec![(0, 4), (4, 5)]);
    // Three panefuls: three full rows, no fourth.
    assert_eq!(rows(12, 4), vec![(0, 4), (4, 8), (8, 12)]);
    assert_eq!(rows(13, 4), vec![(0, 4), (4, 8), (8, 12), (12, 13)]);
    // Empty line: one row to hold the cursor and the gutter number.
    assert_eq!(rows(0, 4), vec![(0, 0)]);
    for (n, w) in [(3, 4), (4, 4), (5, 4), (12, 4), (0, 4), (7, 3)] {
        // Every row is inside the line and they tile it end to end.
        assert_eq!(rows(n, w).last().unwrap().1, n, "{n}/{w}");
        assert!(rows(n, w).windows(2).all(|p| p[0].1 == p[1].0), "{n}/{w}");
        assert!(rows(n, w).iter().all(|&(s, e)| e - s <= w), "{n}/{w}");
    }
    // ...and the invariant that survives word wrap: rows still tile the
    // line end to end, they are just no longer all the pane's width.
    let cells = expand_line("the quick brown fox jumps", 4);
    let rows = rows_of(&cells, 10);
    assert_eq!(rows.first().unwrap().0, 0);
    assert_eq!(rows.last().unwrap().1, cells.len());
    assert!(rows.windows(2).all(|p| p[0].1 == p[1].0));
    assert!(rows.iter().all(|&(s, e)| e - s <= 10));
}

#[test]
fn a_degenerate_pane_width_terminates() {
    // Zero columns: a pane narrower than its own gutter. Dividing by it is
    // the infinite loop; one empty row is the answer that lets the caller
    // move on to the next line.
    let long = unbroken(500);
    assert_eq!(rows_of(&long, 0), vec![(0, 500)]);
    assert_eq!(rows_of(&unbroken(0), 0), vec![(0, 0)]);
    assert_eq!(truncation_marker(500, 0), None); // nowhere to put it
    assert_eq!(cursor_pos(7, &[0], 500, 0), (0, 0));
    // One column: one row per character, and it does terminate.
    assert_eq!(
        rows_of(&unbroken(5), 1),
        vec![(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)]
    );
    assert_eq!(truncation_marker(5, 1), Some(0));
}

#[test]
fn wrapping_measures_display_cells_not_source_chars() {
    // "a\tb" is 3 source chars but 5 cells: 'a', three spaces to the tab
    // stop, 'b'. Wrapping the chars would fit it on one 4-column row.
    let cells = expand_line("a\tb", 4);
    assert_eq!(cells.len(), 5);
    let rows = rows_of(&cells, 4);
    assert_eq!(rows.len(), 2);
    assert_eq!(row_text(&cells, rows[0]), "a   ");
    assert_eq!(row_text(&cells, rows[1]), "b");
    // ...and the cell that starts row 1 still points at its source char.
    assert_eq!(cells[rows[1].0].1, 2);
    // Same at the call site, which is what a source-char implementation
    // would actually get wrong: "a\tb" costs two of the pane's twenty rows
    // where the three-character "abc" costs one, so half as many of them
    // fit. Measured on a file that fills the pane, since a file that does
    // not is answered by its own length whatever its lines cost.
    assert_eq!(wrapped_lines(&"a\tb\n".repeat(20), 20, 4), 10);
    assert_eq!(wrapped_lines(&"abc\n".repeat(20), 20, 4), 20);
}

#[test]
fn wrapping_measures_characters_not_bytes() {
    // 5 chars, 10 bytes. A byte count wraps this into 4 rows and slices a
    // codepoint in half doing it.
    let cells = expand_line("ααααα", 4);
    assert_eq!(cells.len(), 5);
    let rows = rows_of(&cells, 3);
    assert_eq!(rows.len(), 2);
    assert_eq!(row_text(&cells, rows[0]), "ααα");
    assert_eq!(row_text(&cells, rows[1]), "αα");
    // Box-drawing art from the dashboard banner, same story.
    let cells = expand_line("███████╗", 4);
    assert_eq!(cells.len(), 8);
    assert_eq!(rows_of(&cells, 8).len(), 1);
    assert_eq!(rows_of(&cells, 4).len(), 2);
    // At the call site: ten Greek letters are ten cells and twenty bytes, so
    // a byte-measured pane wraps them into five rows instead of three and
    // fits four of them in twenty rows where seven belong — and answers the
    // same as the ASCII line beside it, which is the property.
    assert_eq!(wrapped_lines(&"αααααααααα\n".repeat(20), 20, 4), 7);
    assert_eq!(wrapped_lines(&"aaaaaaaaaa\n".repeat(20), 20, 4), 7);
    // Three cells is one row; three bytes would be two.
    assert_eq!(wrapped_lines(&"ααα\n".repeat(20), 20, 4), 20);
}

#[test]
fn the_marker_replaces_the_last_column_only_when_text_is_hidden() {
    assert_eq!(truncation_marker(9, 10), None); // fits with room to spare
    assert_eq!(truncation_marker(10, 10), None); // fits exactly: no lie
    assert_eq!(truncation_marker(11, 10), Some(9)); // last column, not the 11th
    assert_eq!(truncation_marker(500, 10), Some(9));
    assert_eq!(truncation_marker(0, 10), None);
    // It lands *inside* the pane: the whole point is that it is not itself
    // the overflow it warns about.
    let cols = 30;
    let mc = truncation_marker(500, cols).unwrap();
    assert!(mc < cols);
    let pane = Area { x: 0, y: 0, w: 2 * PAD + cols as i32 * CW, h: 600 };
    let doc = doc_rect(pane, mh(), 0);
    assert!(doc.x + (mc as i32 + 1) * CW <= pane.x + pane.w);
    // And it takes the place of a character rather than following one: the
    // glyphs drawn plus the marker are exactly one paneful.
    assert_eq!(mc + 1, cols);
}

#[test]
fn a_wrapped_offset_round_trips_to_its_row_and_column() {
    // Three lines, and the third is the one word wrap made interesting: its
    // rows are not all the pane's width, so a `vc / cols` round trip would
    // put the cursor on the wrong row.
    for (text, cols) in [("abcdefghij", 4), ("\tfn main() {", 5), ("aaa bb cc dddd", 10)] {
        let cells = expand_line(text, 4);
        let breaks = wrap_breaks(&cells, cols);
        let rows = rows_of(&cells, cols);
        for vc in 0..cells.len() {
            let (r, c) = cursor_pos(vc, &breaks, cells.len(), cols);
            assert!(c < cols, "{text:?} {vc} -> {r},{c}");
            assert_eq!(rows[r].0 + c, vc, "{text:?} {vc} -> {r},{c}");
            assert!(vc >= rows[r].0 && vc < rows[r].1, "{text:?} {vc} -> {r},{c}");
        }
    }
}

#[test]
fn the_cursor_past_the_last_column_is_parked_in_the_margin() {
    // End of a line that exactly fills its last row: cell 8 belongs to a
    // row this line does not own, so it comes back to the trailing margin
    // of row 1 rather than landing on the next buffer line.
    let two_rows = [0usize, 4];
    assert_eq!(cursor_pos(8, &two_rows, 8, 4), (1, 4));
    assert_eq!(cursor_pos(7, &two_rows, 8, 4), (1, 3)); // the last character
    // Truncated: the cursor is somewhere off to the right, and the margin
    // is the only place left to say so. Never past it.
    for vc in [31, 500] {
        assert_eq!(cursor_pos(vc, &[0], 30, 30), (0, 30));
    }
    assert_eq!(cursor_pos(0, &[0], 30, 30), (0, 0));
    // A margin cursor is still inside its pane once trimmed — this is the
    // arithmetic `draw_cursor` protects.
    let cols = 30i32;
    let pane = Area { x: 0, y: 0, w: 2 * PAD + cols * CW, h: 600 };
    let doc = doc_rect(pane, mh(), 0);
    let x = doc.x + cols * CW;
    assert!(x < pane.x + pane.w, "the margin is inside the pane");
    assert!(CW.min(pane.x + pane.w - x) > 0, "and wide enough to see");
}

#[test]
fn a_selection_is_clipped_to_each_row_it_crosses() {
    // The caller passes the row's *end*, which for the highlight is the
    // pane's right edge — see the note at the call site.
    let span = |sel, rs: usize, cols: usize| row_span(sel, rs, rs + cols);
    // Cells 2..9 of a line wrapped at 4: part of row 0, all of row 1, part
    // of row 2.
    assert_eq!(span((2, 9), 0, 4), Some((2, 4)));
    assert_eq!(span((2, 9), 4, 4), Some((0, 4)));
    assert_eq!(span((2, 9), 8, 4), Some((0, 1)));
    assert_eq!(span((2, 9), 12, 4), None); // past the selection
    assert_eq!(span((2, 9), 0, 0), None); // zero-column pane
    // The trailing newline cell of a linewise selection: shown when the row
    // has a column spare, dropped when it would land past the pane edge.
    assert_eq!(span((0, 5), 0, 8), Some((0, 5)));
    assert_eq!(span((0, 5), 0, 4), Some((0, 4)));
    // Never wider than the pane, whatever it is handed.
    for &(s, e) in &[(0usize, 500usize), (0, 5), (7, 9), (100, 200)] {
        if let Some((a, b)) = span((s, e), 0, 30) {
            assert!(b <= 30 && a < b, "{s}..{e} -> {a}..{b}");
        }
    }
}

#[test]
fn viewport_lines_counts_buffer_lines_not_rows() {
    const ROWS: usize = 40;
    let none = || std::iter::empty::<usize>();
    // Truncation: one row each, so the pane's full capacity, file length
    // notwithstanding — unchanged from before wrapping existed.
    assert_eq!(lines_in_rows(std::iter::repeat_n(1, 100), none(), ROWS), ROWS);
    // Wrapped: a line worth several rows crowds the others out.
    assert_eq!(lines_in_rows([10, 10, 10, 10, 1, 1], none(), ROWS), 4);
    // One line taller than the whole pane still counts as one, so scrolling
    // can step over it instead of getting stuck on it.
    assert_eq!(lines_in_rows([100, 1, 1], none(), ROWS), 1);
    assert_eq!(lines_in_rows([100], none(), ROWS), 1);
    // A pane with no room for text advertises no lines: core reads that as
    // zero and clamps, where a lie about one row would scroll by it.
    assert_eq!(lines_in_rows([1, 1], none(), 0), 0);
    assert_eq!(lines_in_rows(none(), none(), 0), 0);
    // Nothing below the view and nothing above it: an empty buffer is zero
    // lines, and core's `len_lines - this` is then 0 either way.
    assert_eq!(lines_in_rows(none(), none(), ROWS), 0);
}

/// The end of the file, which is the case core's scroll clamp is built on:
/// it will not scroll past `len_lines - viewport_lines`, so this number has
/// to be the count of lines that puts the *last* line on the bottom row.
#[test]
fn the_slack_at_the_end_of_a_file_is_filled_by_line_not_by_row() {
    const ROWS: usize = 40;
    // Four lines left below the view, 36 rows spare. Every line one row: the
    // 36 above fill them exactly, so 40 — the pane's capacity, unchanged.
    assert_eq!(
        lines_in_rows([1, 1, 1, 1], std::iter::repeat_n(1, 100), ROWS),
        40
    );
    // The same slack, but the lines above it are four rows each: nine of
    // them fill 36 rows, so the answer is 4 + 9 and *not* 4 + 36.
    //
    // This is the bug. Charging one line per leftover row said 40, core read
    // `len_lines - 40` and scrolled the view up 36 lines — far past the end
    // of the file, taking the last line off the bottom of the window, where
    // it stayed: a full pane reports no slack, so nothing corrected it.
    assert_eq!(
        lines_in_rows([1, 1, 1, 1], std::iter::repeat_n(4, 100), ROWS),
        4 + 9
    );
    // A short file has nothing above to top up with, so it is its own
    // length — and core's `len_lines - this` is 0, which pins it to the top.
    assert_eq!(lines_in_rows([1, 1, 1], std::iter::empty(), ROWS), 3);
    assert_eq!(lines_in_rows([2, 2, 2, 2], std::iter::empty(), ROWS), 4);
}

#[test]
fn a_wrapped_buffer_reports_fewer_lines_than_a_truncated_one() {
    // Four lines: 100 characters, "short", "short", and the empty line the
    // trailing newline leaves behind.
    let buf = Buffer::from_str(&format!("{}\nshort\nshort\n", "x".repeat(100)));
    let mut set = Settings {
        line_numbers: false,
        line_overflow: LineOverflow::Truncate,
        ..Settings::default()
    };
    let ed = Editor::new();
    let m = pane_metrics(&ed, 1);
    // Truncated, every line is one row, so the answer is the pane's height
    // whatever the buffer looks like.
    assert_eq!(visible_lines(m, &buf, (0, 0), 20, 10, &set), 20);
    set.line_overflow = LineOverflow::Wrap;
    // 100 cells in a 10-column pane is 10 rows for the first line alone,
    // then three one-row lines: 13 rows of content and nothing above the
    // view to fill the rest of the pane with, so four lines is the whole
    // answer. Core reads `len_lines - 4` and pins the view to the top,
    // which is where a file shorter than its pane belongs.
    assert_eq!(visible_lines(m, &buf, (0, 0), 20, 10, &set), 4);
    // Scrolled off the top, the seventeen spare rows are filled by walking
    // *back* over the long line — which costs ten rows and buys one line.
    // The old count said 20 here, one line per empty row, and that is the
    // arithmetic that sent the view up past the end of a taller file.
    assert_eq!(visible_lines(m, &buf, (1, 0), 20, 10, &set), 4);
    // Tall enough to matter: the long line alone fills a 5-row pane, and
    // the count must not drop to zero or scrolling stops dead.
    assert_eq!(visible_lines(m, &buf, (0, 0), 5, 10, &set), 1);
    assert_eq!(visible_lines(m, &buf, (0, 0), 0, 10, &set), 0);
    // A pane with no columns must not hang: every line is one row.
    assert_eq!(visible_lines(m, &buf, (0, 0), 5, 0, &set), 4);
}

// --- the gutter -------------------------------------------------------

/// One number per *buffer line*, counted in buffer lines.
///
/// This is the assertion that changed when the gutter stopped counting
/// screen rows. The old rule numbered every visual row, so a line wrapped
/// across three of them showed three descending numbers and read as three
/// lines — and a wrapped line holding the cursor showed its absolute number
/// on one row and a relative number on the others. See `gutter_number` for
/// what that bought and why it was not worth it.
#[test]
fn relative_line_numbers_count_buffer_lines() {
    // Cursor on line 4. Distances are in lines, whatever any of them are
    // doing on screen.
    let label = |line| gutter_number(line, 4, true);
    assert_eq!((label(1), label(2), label(3)), (3, 2, 1));
    assert_eq!((label(5), label(6)), (1, 2), "and below it too");
    // The cursor's own line keeps the absolute buffer line number, 1-based.
    assert_eq!(gutter_number(4, 4, true), 5);
    // With relative off, every line is absolute.
    assert_eq!(gutter_number(1, 4, false), 2);
    assert_eq!(gutter_number(4, 4, false), 5);
}

/// ...and a wrapped line is numbered once, on the row it starts on.
///
/// Asserted through the draw loop's own condition rather than through
/// `gutter_number`, because "how many numbers does a wrapped line get" is a
/// question about the loop, and it is the half of this the user actually
/// sees. `r` is the visual row within the line.
#[test]
fn a_wrapped_line_gets_one_number_on_its_first_row() {
    let on = Settings::default();
    let buf = Buffer::from_str("a long line that wraps\n");
    // The draw loop's own condition. `gutter_on` and not `set.line_numbers`,
    // because the buffer gets the last word — see
    // `the_gutter_is_drawn_exactly_when_columns_were_reserved_for_it`.
    let numbered = |r: usize, set: &Settings| gutter_on(&buf, set) && r == 0;
    assert!(numbered(0, &on));
    assert!(!numbered(1, &on), "a continuation row's gutter stays blank");
    assert!(!numbered(2, &on));

    // ...including in relative mode, which is the case that was wrong: this
    // used to be `r == 0 || relative`, so every row got one.
    let rel = Settings { relative_line_numbers: true, ..on.clone() };
    assert!(numbered(0, &rel));
    assert!(!numbered(1, &rel));

    let off = Settings { line_numbers: false, ..on.clone() };
    assert!(!numbered(0, &off));
}

/// The bug: focus a terminal in a split and the org document beside it
/// stops being centred.
///
/// A measure is drawn per *pane* and there was one in the editor, resolved
/// by `runtime/modes/modes.lisp` from whichever mode was entered last — so
/// giving the keyboard to a shell re-resolved it to "no measure" and took
/// the centring off a pane nobody had touched. The buffer's own measure
/// wins now, exactly as its own gutter already did.
#[test]
fn a_pane_keeps_its_own_measure_when_another_takes_the_keyboard() {
    // What the editor is set to *now*, which is what a terminal claiming no
    // measure leaves behind.
    let set = Settings { text_width: 0, ..Settings::default() };
    let mut org = Buffer::from_str("a paragraph of prose\n");
    org.text_width = Some(20);
    let shell = Buffer::from_str("$ ls\n");

    // The org pane is still measured at 20 columns...
    assert_eq!(measure_px(&org, &set, CW), 20 * CW);
    // ...while the terminal beside it takes the editor's none, which is
    // what a terminal wants: a grid the child owns, full width.
    assert_eq!(measure_px(&shell, &set, CW), 0);

    // And a buffer no mode has spoken for follows the editor, which is the
    // fallback that keeps `(set-text-width n)` in a config meaningful.
    let plain = Buffer::from_str("");
    let wide = Settings { text_width: 80, ..Settings::default() };
    assert_eq!(measure_px(&plain, &wide, CW), 80 * CW);
}

#[test]
fn the_gutter_is_sized_from_the_whole_file() {
    let set = Settings::default();
    let short = Buffer::from_str("a\nb\n");
    let long = Buffer::from_str(&"x\n".repeat(1500));
    // Three digits minimum, so a short file's text does not sit flush left.
    assert_eq!(gutter_digits(&short), 3);
    assert_eq!(gutter_digits(&long), 4);
    assert_eq!(gutter_w(&short, &set, CW), 4 * CW);
    assert_eq!(gutter_w(&long, &set, CW), 5 * CW);
    // Off: the text starts at the document edge and gets those columns back.
    let off = Settings { line_numbers: false, ..set.clone() };
    assert_eq!(gutter_w(&long, &off, CW), 0);
}

/// The gutter is a fact about the *buffer*, not about the editor — which is
/// the whole point, because it is drawn once per pane. Two buffers on screen
/// at once must be able to disagree, and before this they could not: the
/// setting was global, so opening prose took the numbers off the source file
/// beside it and the winner was whichever mode was entered last.
#[test]
fn each_buffer_answers_the_gutter_question_for_itself() {
    let set = Settings::default(); // editor-wide: on
    let code = Buffer::from_str("fn main() {}\n");
    let mut prose = Buffer::from_str("Once upon a time\n");
    prose.line_numbers = Some(false);

    assert_eq!(gutter_w(&code, &set, CW), 4 * CW, "code keeps its gutter");
    assert_eq!(gutter_w(&prose, &set, CW), 0, "prose beside it does not");

    // ...and the buffer can dissent the other way too, so turning numbers
    // off globally still leaves a buffer able to ask for them.
    let off = Settings { line_numbers: false, ..set.clone() };
    let mut wants = Buffer::from_str("1\n2\n");
    wants.line_numbers = Some(true);
    assert_eq!(gutter_w(&code, &off, CW), 0);
    assert_eq!(gutter_w(&wants, &off, CW), 4 * CW);

    // A dashboard and a terminal never have one, whatever anybody set:
    // there are no buffer lines to number. Not a policy Lisp has to
    // remember — the renderer knows what those two are.
    for kind in [BufferKind::Dashboard, BufferKind::Terminal] {
        let mut b = Buffer::from_str("x\n");
        b.kind = kind;
        b.line_numbers = Some(true);
        assert_eq!(gutter_w(&b, &set, CW), 0, "{kind:?} shows no gutter");
    }
}

/// The gutter's *ink* and the gutter's *columns* are one decision.
///
/// They were two, and on the configuration we ship they disagreed on every
/// org buffer: `init.lisp` says `(set-line-numbers t)` and
/// `(set-no-gutter-modes '("org-mode" …))`, so `Buffer::line_numbers` is
/// `Some(false)` and the width came out zero — while the draw loop asked
/// `settings.line_numbers`, said yes, and wrote `format!("{n:>3}")` at
/// `doc.x`, which with no gutter reserved is the first three characters of
/// the line. Prose with its first three letters overprinted by a number.
///
/// Asserted as the equivalence rather than as a pixel, because the equivalence
/// is the invariant: whatever decides one has to decide the other.
#[test]
fn the_gutter_is_drawn_exactly_when_columns_were_reserved_for_it() {
    let set = Settings::default(); // editor-wide: on, as `init.lisp` sets it
    let mut org = Buffer::from_str("* A heading\nand its prose\n");
    org.major_mode = "org-mode".into();
    org.line_numbers = Some(false); // what `set-no-gutter-modes` parks here

    // The draw loop's condition, and the width, from one answer.
    for buf in [&org, &Buffer::from_str("fn main() {}\n")] {
        assert_eq!(
            gutter_on(buf, &set),
            gutter_w(buf, &set, CW) > 0,
            "ink and columns disagree for {:?}",
            buf.major_mode
        );
    }
    assert!(!gutter_on(&org, &set), "no gutter, so no number over the text");

    // ...and the other three corners of the same matrix, including a buffer
    // dissenting *into* a gutter the editor has turned off.
    let off = Settings { line_numbers: false, ..set.clone() };
    let mut wants = Buffer::from_str("1\n2\n");
    wants.line_numbers = Some(true);
    for (buf, s) in [(&wants, &off), (&wants, &set), (&org, &off)] {
        assert_eq!(gutter_on(buf, s), gutter_w(buf, s, CW) > 0);
    }
    assert!(gutter_on(&wants, &off));

    // A dashboard and a terminal have no lines to number, so neither half
    // fires however loudly anyone asked.
    for kind in [BufferKind::Dashboard, BufferKind::Terminal] {
        let mut b = Buffer::from_str("x\n");
        b.kind = kind;
        b.line_numbers = Some(true);
        assert!(!gutter_on(&b, &set), "{kind:?}");
        assert_eq!(gutter_w(&b, &set, CW), 0, "{kind:?}");
    }
}

/// A truncated line spends one visual row, whatever an image on it claims —
/// and the slice the draw loop takes out of its cells stays inside them.
///
/// The failing shape: truncation on, a line a little wider than the pane, and
/// an overlay image tall enough to want three display rows. `need` is a `max`
/// over the two claims, so the loop was granted three rows and walked
/// `wrap_rows` three times — on a line it had already decided to cut at row
/// zero. Row 1 then sliced `cells[cols .. cols + (cols - 1)]`, because the
/// truncation marker pins `shown` at `cols - 1` on *every* row, and a line of
/// `cols + 1` cells has nothing like that much left. An index panic, taking
/// the frame and the editor with it.
///
/// Asserted through [`drawn_rows`] because that is the function the loop
/// calls; the arithmetic below it is the loop's, transcribed.
#[test]
fn a_truncated_line_stays_one_row_even_under_a_tall_image() {
    let cols = 30usize;
    // One cell past the pane: the narrowest line that both trips the marker
    // and is too short for a second full row.
    let cells = expand_line(&"x".repeat(cols + 1), 4);
    let marker = truncation_marker(cells.len(), cols);
    assert_eq!(marker, Some(cols - 1), "the line is wide enough to be cut");

    // Truncation: one visual row of text, and an image claiming three.
    let (text_rows, tall, image) = (1usize, 1usize, 3usize);
    let need = (text_rows * tall).max(image);
    let rows_left = 8usize;
    let shown_rows = drawn_rows(need.min(rows_left), tall, text_rows);
    assert_eq!(shown_rows, 1, "a truncated line is one row however tall");

    // ...and every row it does walk indexes inside the line. This is the
    // slice that panicked.
    for (rs, re) in rows_of(&cells, cols).into_iter().take(shown_rows) {
        let shown = marker.unwrap_or(re - rs);
        assert!(
            rs + shown <= cells.len(),
            "cells[{rs}..{}] is past {}",
            rs + shown,
            cells.len()
        );
    }

    // The counting twins already believed this, which is why the draw loop
    // disagreeing with them was the bug rather than the feature: one row for
    // the line, whatever is on it.
    let mut buf = Buffer::from_str(&"x".repeat(cols + 1));
    buf.line_numbers = Some(false);
    let ed = Editor::new();
    assert_eq!(line_rows(click_metrics(&ed), &buf, 0, cols as i32 * CW, false, 4), 1);

    // Wrapping is untouched: there the text really does own those rows, and
    // `take` was never the thing bounding them.
    let wrapped = rows_of(&cells, cols).len();
    assert_eq!(wrapped, 2);
    assert_eq!(drawn_rows(wrapped * tall, tall, wrapped), 2);
    // A 2× line still claims two display rows per visual row, and the row
    // budget still cuts it at the bottom of the pane rather than the clamp.
    assert_eq!(drawn_rows(4, 2, wrapped), 2);
    assert_eq!(drawn_rows(1, 2, wrapped), 1, "half a scaled row still draws");
}

#[test]
fn neither_mode_puts_a_cell_outside_its_pane() {
    // A 30-column left pane and a 500-character line, in both modes: every
    // column that gets drawn ends inside the pane, cursor and marker
    // included. This is the bug the whole feature exists for.
    let pane = Area { x: 0, y: 0, w: 2 * PAD + 30 * CW, h: 600 };
    let doc = doc_rect(pane, mh(), 0);
    let right = pane.x + pane.w;
    let cells = expand_line(&"x".repeat(500), 4);

    for &(wrap, cols) in &[(false, 30usize), (true, 30)] {
        let breaks = if wrap { wrap_breaks(&cells, cols) } else { vec![0] };
        let need = breaks.len();
        let marker = (!wrap).then(|| truncation_marker(cells.len(), cols)).flatten();
        for (rs, re) in wrap_rows(&breaks, cells.len()).take(need) {
            let shown = marker.unwrap_or(re - rs);
            assert!(shown <= cols, "wrap={wrap}");
            assert!(doc.x + shown as i32 * CW <= right, "wrap={wrap}");
            if let Some(mc) = marker {
                assert!(doc.x + (mc as i32 + 1) * CW <= right, "marker spills");
            }
            // The selection of the entire line, clipped to this row.
            let (a, b) = row_span((0, cells.len() + 1), rs, rs + cols).unwrap();
            assert!(doc.x + b as i32 * CW <= right, "selection spills");
            assert!(b > a);
        }
        // The cursor at end of line — the position that used to be drawn at
        // column 500 and left to the clip rect to hide.
        let (_, cc) = cursor_pos(cells.len(), &breaks, cells.len(), cols);
        let x = doc.x + cc as i32 * CW;
        assert!(x <= right, "cursor at {x} outside {pane:?}");
        // `draw_cursor` trims it; a whole cell here would overhang.
        assert!(x + CW.min(right - x) <= right, "trimmed cursor spills");
    }
}

/// Every row the child is told it has must be one the draw loop will draw.
///
/// The bug this pins: rows came from `pane.h / line_h - 1` — one text row
/// for the modeline and nothing for its padding, its reliefs or the
/// document's own `PAD` — while the glyphs were laid out inside `doc_rect`
/// and dropped at the first row that crossed its bottom edge. So the shell
/// wrote its prompt onto a row that was never on the screen.
///
/// Asserted against `doc_rect` rather than against a number, because the
/// number is exactly what must not be written down twice.
#[test]
fn every_terminal_row_the_child_is_given_actually_fits() {
    let set = Settings::default();
    // Sizes that are not multiples of the cell, which is where an off-by-one
    // hides: a pane that divides evenly forgives the missing insets.
    for pane in [
        Area { x: 0, y: 0, w: 1100, h: 760 },
        Area { x: 550, y: 100, w: 553, h: 301 },
        Area { x: 0, y: 0, w: 40, h: 30 }, // smaller than one modeline
    ] {
        let (cols, rows) = terminal_grid(CW, LH, &set, pane);
        let doc = doc_rect(pane, modeline_h(LH, &set), 0);

        // The draw loop's own conditions, from `draw_terminal`.
        let last_row_bottom = doc.y + (rows as i32 - 1) * LH + LH;
        let last_col_right = doc.x + (cols as i32 - 1) * CW + CW;
        assert!(
            last_row_bottom <= doc.y + doc.h || rows == 1,
            "row {} of {pane:?} is drawn past the bottom of {doc:?}",
            rows - 1
        );
        assert!(
            last_col_right <= doc.x + doc.w || cols == 1,
            "column {} of {pane:?} is drawn past the right of {doc:?}",
            cols - 1
        );
    }
}

/// ...and it must not be short, either — a terminal that gives back rows it
/// could have drawn is a smaller shell than the pane paid for.
#[test]
fn a_terminal_uses_every_row_the_pane_can_hold() {
    let set = Settings::default();
    let pane = Area { x: 0, y: 0, w: 1100, h: 760 };
    let (cols, rows) = terminal_grid(CW, LH, &set, pane);
    let doc = doc_rect(pane, modeline_h(LH, &set), 0);
    assert!(
        doc.y + rows as i32 * LH + LH > doc.y + doc.h,
        "one more row would have fitted"
    );
    assert!(
        doc.x + cols as i32 * CW + CW > doc.x + doc.w,
        "one more column would have fitted"
    );
    // And the old arithmetic really was wrong, so this cannot pass vacuously.
    assert!(
        rows < ((pane.h / LH) - 1) as usize,
        "the pane-height-minus-one-row estimate should be the larger"
    );
}

// --- panes ------------------------------------------------------------

#[test]
fn a_panes_document_stops_above_its_modeline() {
    let pane = Area { x: 550, y: 100, w: 450, h: 300 };
    let doc = doc_rect(pane, mh(), 0);
    let strip = modeline_rect(pane, mh());
    assert!(doc.x >= pane.x && doc.y >= pane.y, "{doc:?} outside {pane:?}");
    assert!(doc.x + doc.w <= pane.x + pane.w, "{doc:?} outside {pane:?}");
    assert!(doc.y + doc.h <= strip.y, "{doc:?} runs into {strip:?}");
    // Every row it advertises fits in what is left.
    let rows = doc_lines(pane, mh(), LH);
    assert_eq!(rows, (doc.h / LH) as usize);
    assert!(doc.y + rows as i32 * LH <= strip.y);
}

#[test]
fn a_pane_too_short_for_a_line_gets_no_lines() {
    for h in [-5, 0, 1, mh(), mh() + PAD, mh() + PAD + LH - 1] {
        let pane = Area { x: 0, y: 0, w: 400, h };
        assert_eq!(doc_lines(pane, mh(), LH), 0, "h={h}");
        let doc = doc_rect(pane, mh(), 0);
        assert!(doc.w >= 0 && doc.h >= 0, "h={h} -> {doc:?}");
    }
    // One pixel more than the chrome plus a line, and one row appears.
    let pane = Area { x: 0, y: 0, w: 400, h: mh() + PAD + LH };
    assert_eq!(doc_lines(pane, mh(), LH), 1);
    assert_eq!(doc_lines(pane, mh(), 0), doc_rect(pane, mh(), 0).h as usize); // no /0
}

#[test]
fn every_pane_pays_for_its_own_modeline() {
    let area = zemacs_core::Rect::new(0, 0, 1000, 600);
    let lines = |p: &zemacs_core::frame::Pane| doc_lines(area_of(p.rect), mh(), LH);

    let f = zemacs_core::Frame::new(0);
    let whole = lines(&f.panes(area)[0]);
    assert!(whole > 0);

    let mut f = zemacs_core::Frame::new(0);
    f.split(zemacs_core::frame::Split::Rows);
    let panes = f.panes(area);
    let (top, bottom) = (lines(&panes[0]), lines(&panes[1]));
    assert!(top > 0 && bottom > 0);
    // Strictly fewer than one window over the same height: two modelines
    // and two divider halves came out of the middle.
    assert!(top + bottom < whole, "{top}+{bottom} vs {whole}");

    // Side by side changes nothing vertically.
    let mut f = zemacs_core::Frame::new(0);
    f.split(zemacs_core::frame::Split::Columns);
    for p in &f.panes(area) {
        assert_eq!(lines(p), whole);
    }
}

#[test]
fn a_long_line_is_cut_at_the_panes_last_whole_column() {
    assert_eq!(visible_cols(30 * CW, CW), 30);
    assert_eq!(visible_cols(30 * CW + CW - 1, CW), 30); // no partial column
    assert_eq!(visible_cols(0, CW), 0);
    assert_eq!(visible_cols(-40, CW), 0); // pane narrower than its gutter
    assert_eq!(visible_cols(100, 0), 100); // never divides by zero

    // The real case: 500 characters in a 30-column left pane. The last cell
    // drawn ends inside the pane, so the right pane keeps its pixels.
    let pane = Area { x: 0, y: 0, w: 2 * PAD + 30 * CW, h: 600 };
    let doc = doc_rect(pane, mh(), 0);
    let cols = visible_cols(doc.w, CW);
    assert_eq!(cols, 30);
    let cells = expand_line(&"x".repeat(500), 4);
    assert!(cells.len() > cols);
    let last = doc.x + (cols as i32 - 1) * CW;
    assert!(last + CW <= pane.x + pane.w, "{last} spills out of {pane:?}");
}

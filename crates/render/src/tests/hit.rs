//! Pointing: clicks on text, wrapped, scaled and centred lines, below an
//! equation and past the end; mouse coordinates; the modeline; the wheel.

use super::*;
use crate::line_marks::chosen;

/// The symptom, end to end: click the line under a display equation and
/// point lands on *that* line.
///
/// [`offset_at`] is the draw loop's twin and it spent one row on a line the
/// draw loop spent three on, so every line below an equation was two rows
/// out of step — click "after" and point landed on "intro", or on nothing at
/// all past the end of the file.
#[test]
fn a_click_below_a_display_equation_lands_on_the_line_below_it() {
    let set = Settings { line_numbers: false, ..Settings::default() };
    let pane = Area { x: 0, y: 0, w: 40 * CW, h: 9 * LH + 2 * PAD };
    // 60 pixels in the LH/CW box `click_metrics` uses is three rows, the
    // same shape as the test above.
    let ed = typeset("intro\n$$x^2$$\nafter\n", 60, (6, 13));
    let buf = &ed.buffer;
    let m = click_metrics(&ed);
    assert_eq!(image_tall(m, buf, 1), 3);
    let win = Window {
        id: 0,
        buffer: buf.id,
        cursor: 0,
        view: Viewport { viewport_lines: 8, ..Default::default() },
        zoom: 100,
    };
    let doc = doc_rect(pane, RIM, 0);
    let hit = |row: i32, col: i32| {
        offset_at(m, buf, &win, &set, pane, RIM,
                  doc.x + col * CW + CW / 2, doc.y + row * LH + LH / 2)
    };

    // Row 0 is "intro" and rows 1, 2 and 3 are all the equation's line: the
    // draw loop grew it to hold the bitmap, so those rows belong to it and
    // to nothing else.
    assert_eq!(hit(0, 0), 0);
    for row in 1..=3 {
        let at = hit(row, 0);
        assert_eq!(buf.text.char_to_line(at), 1, "row {row} is the equation's");
    }
    // ...and "after" begins on row 4. This is the assertion that failed:
    // without the image counted it began on row 2, so a click on the line
    // the eye reads as "after" answered two lines above it.
    assert_eq!(hit(4, 0), buf.line_start(2), "'a' of after");
    assert_eq!(hit(4, 3), buf.line_start(2) + 3, "'e' of after");
    // Below the last line is still the end of the buffer, not a row inside
    // the equation.
    assert_eq!(hit(7, 0), buf.len_chars());
}

/// The rows past the end of the document: where they begin, and that a
/// click in one of them is `point-max`.
///
/// `scroll-past-end` is a *clamp* in core and nothing else — the renderer
/// needed no change, because the draw loop and [`offset_at`] both stop at
/// `len_lines()` and always have, so the rows below the last line hold no
/// text and the gutter numbers none of them. That is the claim worth
/// pinning, and it is pinned against the two things that changed a line's
/// row count today: the first empty row has to sit under the *last drawn
/// row*, which is three rows down a line carrying an equation and no rows
/// down a line a fold is hiding. Count either wrong and the first "empty"
/// row is a row the document still owns — which is the bug the image work
/// fixed, one row-count later.
#[test]
fn the_rows_past_the_end_begin_under_the_last_drawn_row() {
    let set = Settings { line_numbers: false, ..Settings::default() };
    let pane = Area { x: 0, y: 0, w: 40 * CW, h: 9 * LH + 2 * PAD };
    // No trailing newline, so `last_line` is the rope's last line too and
    // the numbers below are about the file rather than about the phantom.
    let mut ed = typeset("intro\n$$x^2$$\nafter\nhead\nhidden\ntail", 60, (6, 13));
    // Fold "hidden" under "head", so line 4 spans a line and costs no row.
    let (head, hidden) = (ed.buffer.line_start(3), ed.buffer.line_start(4));
    let id = ed.make_overlay(head, hidden + 1);
    ed.apply(zemacs_core::EditorCommand::Overlay(
        zemacs_core::OverlayEdit::Fold(id, true),
    ));

    let buf = &ed.buffer;
    let m = click_metrics(&ed);
    assert_eq!(image_tall(m, buf, 1), 3, "the equation's line is three rows");
    assert_eq!(line_rows(m, buf, 4, 40 * CW, false, 4), 0, "folded away");

    let win = Window {
        id: 0,
        buffer: buf.id,
        cursor: 0,
        view: Viewport { viewport_lines: 8, ..Default::default() },
        zoom: 100,
    };
    let doc = doc_rect(pane, RIM, 0);
    let hit = |win: &Window, row: i32| {
        offset_at(m, buf, win, &set, pane, RIM,
                  doc.x + CW / 2, doc.y + row * LH + LH / 2)
    };
    let line_of = |at: usize| buf.text.char_to_line(at);

    // Row 0 is "intro", rows 1-3 the equation, row 4 "after", row 5 "head"
    // — and row 6 is "tail", because the folded line between them is spent
    // as a line and not as a row.
    assert_eq!(line_of(hit(&win, 4)), 2, "after");
    assert_eq!(line_of(hit(&win, 5)), 3, "head");
    assert_eq!(line_of(hit(&win, 6)), 5, "tail — the fold cost no row");
    // ...so row 7 is the first row past the end of the document, and a
    // click in it is the end of the buffer, exactly as a click under a
    // short file already was.
    assert_eq!(hit(&win, 7), buf.len_chars(), "point-max");
    assert_eq!(hit(&win, 8), buf.len_chars());

    // And scrolled all the way out, which is where core's new clamp stops:
    // the last line on the top row, every row under it empty. Nothing here
    // knows about the setting — it is the same loop, given a scroll offset
    // that used to be unreachable.
    let out = Window { view: Viewport { scroll: buf.last_line(), ..win.view }, ..win };
    assert_eq!(line_of(hit(&out, 0)), 5, "tail, alone on the top row");
    for row in 1..=8 {
        assert_eq!(hit(&out, row), buf.len_chars(), "row {row} is past the end");
    }
}

/// A click on a typeset line reads *that line's* grid. The draw loop and
/// [`offset_at`] are twins, and a scale is the newest way for them to come
/// apart: a heading's cells are wider and its rows are taller, so a pointer
/// halfway across one is not halfway along its text.
#[test]
fn a_click_on_a_scaled_line_reads_its_own_grid() {
    let set = Settings {
        line_numbers: false, // no gutter, so a column is a column
        ..Settings::default()
    };
    let pane = Area { x: 0, y: 0, w: 40 * CW + 2 * PAD, h: 9 * LH + 2 * PAD };
    let mut ed = Editor::new();
    ed.buffer = Buffer::from_str("HEADING\nbody text\n");
    let id = ed.make_overlay(0, 7);
    ed.apply(zemacs_core::EditorCommand::Overlay(
        zemacs_core::OverlayEdit::Scale(id, Some(200)),
    ));
    let buf = &ed.buffer;
    let win = Window {
        id: 0,
        buffer: buf.id,
        cursor: 0,
        view: Viewport { viewport_lines: 8, ..Default::default() },
        zoom: 100,
    };
    let doc = doc_rect(pane, RIM, 0);
    let m = click_metrics(&ed);
    // A pixel, rather than a column: which column it is, is the question.
    let hit = |row: i32, px: i32| {
        offset_at(m, buf, &win, &set, pane, RIM,
                  doc.x + px, doc.y + row * LH + LH / 2)
    };

    // The heading's cells are twice as wide, so the character under a
    // pointer two body-cells along is the *first* one, not the third.
    assert_eq!(hit(0, CW + CW / 2), 0, "still 'H' at 2x");
    assert_eq!(hit(0, 2 * CW + CW / 2), 1, "'E'");
    // The heading owns both of the first two rows, so row 1 is still it...
    assert_eq!(hit(1, CW / 2), 0);
    // ...and the body line only begins on the third.
    assert_eq!(hit(2, CW / 2), buf.line_start(1));
    assert_eq!(hit(2, CW + CW / 2), buf.line_start(1) + 1, "body is 1x again");
}

/// A click lands on the character under the pointer, through every layout
/// step between the two: the gutter, the pane's scroll, a tab spread over
/// several cells, a wide glyph spread over two, and a wrapped line spread
/// over several rows.
#[test]
fn a_click_lands_on_the_character_under_it() {
    // Big enough for eight rows of text plus a modeline.
    let pane = Area { x: 0, y: 0, w: 40 * CW, h: 9 * LH + 2 * PAD };
    let set = Settings::default();
    let buf = Buffer::from_str("alpha\n\tbeta\n漢字 kanji\nomega");
    let win = Window {
        id: 0,
        buffer: buf.id,
        cursor: 0,
        view: Viewport { viewport_lines: 8, ..Default::default() },
        zoom: 100,
    };
    let doc = doc_rect(pane, RIM, 0);
    let gutter = gutter_w(&buf, &set, CW);
    let ed = Editor::new();
    let m = click_metrics(&ed);
    // The centre of the cell at (row, col), which is where a pointer is.
    let hit = |row: i32, col: i32| {
        let x = doc.x + gutter + col * CW + CW / 2;
        let y = doc.y + row * LH + LH / 2;
        offset_at(m, &buf, &win, &set, pane, RIM, x, y)
    };

    assert_eq!(hit(0, 0), 0, "first character of the file");
    assert_eq!(hit(0, 3), 3, "'h' of alpha");
    // Past the end of a five-character line: one past the last character,
    // never the newline and never the line below.
    assert_eq!(hit(0, 30), 5);
    // A click in the gutter is column zero of that row, not a negative one.
    assert_eq!(
        offset_at(m, &buf, &win, &set, pane, RIM, doc.x, doc.y + LH / 2),
        0
    );

    // Line 1 is "\tbeta": the tab is one character occupying `tab_width`
    // cells, so every cell across it answers the tab itself, and 'b' is at
    // the cell after them.
    let line1 = buf.line_start(1);
    assert_eq!(hit(1, 0), line1);
    assert_eq!(hit(1, set.tab_width as i32 - 1), line1, "still the tab");
    assert_eq!(hit(1, set.tab_width as i32), line1 + 1, "'b' of beta");

    // Line 2 is "漢字 kanji": two cells per kanji, and clicking either half
    // of one lands on the character rather than beside it.
    let line2 = buf.line_start(2);
    assert_eq!(hit(2, 0), line2);
    assert_eq!(hit(2, 1), line2, "the right half of 漢 is still 漢");
    assert_eq!(hit(2, 2), line2 + 1, "字");
    assert_eq!(hit(2, 4), line2 + 2, "the space");

    // Scrolling moves what the top row shows, and nothing else.
    let scrolled = Window { view: Viewport { scroll: 2, ..win.view }, ..win };
    assert_eq!(
        offset_at(m, &buf, &scrolled, &set, pane, RIM,
                  doc.x + gutter + CW / 2, doc.y + LH / 2),
        line2
    );

    // Below the last line: the end of the buffer, as Emacs does.
    assert_eq!(hit(7, 0), buf.len_chars());
}

/// Wrapping is the case the arithmetic is easiest to get wrong: one buffer
/// line owns several pane rows, so the rows spent before the next line are
/// not the lines above it.
#[test]
fn a_click_on_a_wrapped_line_counts_rows_not_lines() {
    let set = Settings {
        line_overflow: LineOverflow::Wrap,
        line_numbers: false, // no gutter, so a column is a column
        ..Settings::default()
    };
    // Ten columns of text; "0123456789abcdefghij" is exactly two rows.
    let pane = Area { x: 0, y: 0, w: 10 * CW + 2 * PAD, h: 9 * LH + 2 * PAD };
    let buf = Buffer::from_str("0123456789abcdefghij\ntail");
    let win = Window {
        id: 0,
        buffer: buf.id,
        cursor: 0,
        view: Viewport { viewport_lines: 8, wrap_cols: 10, ..Default::default() },
        zoom: 100,
    };
    let doc = doc_rect(pane, RIM, 0);
    let ed = Editor::new();
    let m = click_metrics(&ed);
    let hit = |row: i32, col: i32| {
        offset_at(m, &buf, &win, &set, pane, RIM,
                  doc.x + col * CW + CW / 2, doc.y + row * LH + LH / 2)
    };

    assert_eq!(hit(0, 0), 0);
    assert_eq!(hit(0, 9), 9, "last cell of the first row");
    assert_eq!(hit(1, 0), 10, "'a' — the continuation row, same buffer line");
    assert_eq!(hit(1, 9), 19);
    // Only *now* does the second buffer line begin, on the third pane row.
    assert_eq!(hit(2, 0), buf.line_start(1));
}

/// Word wrap moves a word down whole, so a row can end short of the edge
/// and the next one starts wherever `wrap_breaks` put it — not at
/// `row * cols`. Counting it the second way put every click on a
/// continuation row late by the slack of the rows above it: a word or two.
#[test]
fn a_click_on_a_word_wrapped_row_lands_on_the_word_under_it() {
    let set = Settings {
        line_overflow: LineOverflow::Wrap,
        line_numbers: false,
        ..Settings::default()
    };
    let pane = Area { x: 0, y: 0, w: 10 * CW + 2 * PAD, h: 9 * LH + 2 * PAD };
    // "aaaa " fills five of ten cells; "bbbbbb" does not fit in the other
    // five, so it starts the second row.
    let buf = Buffer::from_str("aaaa bbbbbb cc");
    let win = Window {
        id: 0,
        buffer: buf.id,
        cursor: 0,
        view: Viewport { viewport_lines: 8, wrap_cols: 10, ..Default::default() },
        zoom: 100,
    };
    let doc = doc_rect(pane, RIM, 0);
    let ed = Editor::new();
    let m = click_metrics(&ed);
    let hit = |row: i32, col: i32| {
        offset_at(m, &buf, &win, &set, pane, RIM,
                  doc.x + col * CW + CW / 2, doc.y + row * LH + LH / 2)
    };

    assert_eq!(hit(1, 0), 5, "the first b, where the second row starts");
    assert_eq!(hit(1, 7), 12, "the first c");
    // The empty end of a short row belongs to that row's last character,
    // not to whatever the next row has in that column.
    assert_eq!(hit(0, 8), 4);
}

/// A centred measure is only worth having if the mouse agrees with it, so
/// this is the same click test one pane-width to the right: with
/// `text_width` set, column zero is no longer at the pane's left edge, and
/// every step between a pixel and a character has to have moved with it.
///
/// The failure this exists to catch is the tempting one — centring by
/// shifting the glyphs at draw time and leaving the layout alone — which
/// looks perfect until you click, and then puts point a dozen characters to
/// the left of the pointer.
#[test]
fn a_click_lands_on_the_character_under_it_in_a_centred_measure() {
    // A 60-column pane holding a 20-column measure: 20 columns of margin on
    // each side, which is a large enough offset that an un-inset hit test
    // could not accidentally pass.
    // Truncated, because the right-margin case below is about the marker;
    // the wrapped version of it is `..._on_a_word_wrapped_row_...`.
    let set = Settings {
        line_numbers: false, // no gutter, so a column is a column
        text_width: 20,
        line_overflow: LineOverflow::Truncate,
        ..Settings::default()
    };
    let pane = Area { x: 0, y: 0, w: 60 * CW + 2 * PAD, h: 9 * LH + 2 * PAD };
    //                            0         1         2         3
    //                            0123456789012345678901234567890123
    let buf = Buffer::from_str("alpha beta gamma delta epsilon zeta\nsecond line");
    let win = Window {
        id: 0,
        buffer: buf.id,
        cursor: 0,
        view: Viewport { viewport_lines: 8, wrap_cols: 20, ..Default::default() },
        zoom: 100,
    };

    // The buffer has no measure of its own, so it takes the editor's — the
    // fallback half of `measure_px`.
    let doc = doc_rect(pane, RIM, measure_px(&buf, &set, CW));
    assert_eq!(doc.w, 20 * CW, "the measure is the text column's width");
    assert_eq!(doc.x, PAD + 20 * CW, "...and it is centred in the pane");

    let ed = Editor::new();
    let m = click_metrics(&ed);
    let hit = |col: i32| {
        offset_at(m, &buf, &win, &set, pane, RIM,
                  doc.x + col * CW + CW / 2, doc.y + LH / 2)
    };
    assert_eq!(hit(0), 0, "the first character, twenty columns in");
    assert_eq!(hit(6), 6, "'b' of beta");
    // Left of the measure is column zero of that row, exactly as a click in
    // the gutter is: the margin is chrome, not text you can point into.
    assert_eq!(
        offset_at(m, &buf, &win, &set, pane, RIM, pane.x, doc.y + LH / 2),
        0
    );
    // Right of it, the margin is not text: the pointer is clamped to one
    // column past the measure rather than answering the 40th character of a
    // line that is only twenty columns wide on screen. Column 19 carries
    // the truncation marker, so character 20 is exactly what that marker
    // stands for — the first of the tail it is hiding.
    assert_eq!(
        offset_at(m, &buf, &win, &set, pane, RIM,
                  pane.x + pane.w - 1, doc.y + LH / 2),
        20
    );

    // Turning the measure off moves the *same pixel* twenty columns along
    // the line, which is the proof that the two layouts really do differ
    // and that `doc_rect` is the only thing that made them.
    let full = Settings { text_width: 0, ..set.clone() };
    assert_eq!(
        offset_at(m, &buf, &win, &full, pane, RIM,
                  doc.x + CW / 2, doc.y + LH / 2),
        20
    );
}

#[test]
fn mouse_coordinates_are_scaled_into_drawable_pixels() {
    assert_eq!(scale_point(1.0, 0, 0), (0, 0));
    assert_eq!(scale_point(1.0, 137, 42), (137, 42));
    // Retina: SDL reports the click in window points while every pane
    // rectangle is in drawable pixels. Identity here puts a divider grab in
    // the wrong half of the window.
    assert_eq!(scale_point(2.0, 137, 42), (274, 84));
    assert_eq!(scale_point(2.0, 1, 1), (2, 2));
    // Fractional scales round rather than truncate, so the pixel picked is
    // the one under the pointer.
    assert_eq!(scale_point(1.5, 3, 5), (5, 8));
}

/// Clicking the strip names the segment under the pointer, not the text.
///
/// The three cases that are easy to get wrong and impossible to see: the
/// boundary between two adjacent segments, the right-hand group being
/// measured from the far edge, and a pane too narrow to hold all of that group,
/// where the widest of it goes and the left one has the room.
#[test]
fn a_click_on_the_modeline_names_the_segment_it_landed_on() {
    let mut ed = Editor::new();
    ed.modeline.clear();
    ed.modeline.push(false, zemacs_core::modeline::Spec::text(" %m "));
    ed.modeline.push(false, zemacs_core::modeline::Spec::text("  %b"));
    ed.modeline.push(true, zemacs_core::modeline::Spec::text("%l:%c"));
    let ed = ed;

    let (left, right) = modeline::drawn(&ed, &ed.buffer, true);
    // ` DASHBOARD ` is eleven cells, then two spaces and the buffer name.
    let at = |cols, col| modeline_segment_at(&left, &right, cols, col).map(|(t, _)| t);
    assert_eq!(at(80, 0), Some(" %m "));
    assert_eq!(at(80, 10), Some(" %m "));
    // ...and the very next cell belongs to its neighbour, which is the one
    // boundary a fencepost error hides in.
    assert_eq!(at(80, 11), Some("  %b"));

    // The right group is measured from the right edge: `1:1` is three cells,
    // so on an 80-column strip it owns 77, 78 and 79 and nothing before.
    assert_eq!(at(80, 79), Some("%l:%c"));
    assert_eq!(at(80, 77), Some("%l:%c"));
    assert_eq!(at(80, 76), None);

    // A pane with no room for the right group leaves it out, and the left one
    // has the strip. `saturating_sub` also has to survive a pane of nothing.
    assert_eq!(at(3, 2), None);
    assert_eq!(at(3, 1), Some(" %m "));
    assert_eq!(at(0, 0), None);

    // Of a right group with room for some, the widest goes first.
    let mut right = right;
    right.insert(0, ("%n", modeline::Segment { text: "+some-minor-mode ".into(), ..right[0].1.clone() }));
    let at = |cols, col| modeline_segment_at(&left, &right, cols, col).map(|(t, _)| t);
    assert_eq!((at(40, 20), at(40, 21), at(40, 39)), (Some("%n"), Some("%n"), Some("%l:%c")));
    assert_eq!((at(24, 5), at(24, 20), at(24, 23)), (Some(" %m "), None, Some("%l:%c")));
}

/// A row of a listing is taken hold of whole, so where a line is has to be where a
/// click on it lands, on every line and in a view that starts part of the way
/// down one.
#[test]
fn a_line_is_where_a_click_lands_on_it() {
    let set = Settings { line_numbers: false, ..Settings::default() };
    let pane = Area { x: 30, y: 10, w: 40 * CW, h: 9 * LH + 2 * PAD };
    let ed = typeset("intro\n$$x^2$$\nafter  \n\nthe last of them", 60, (6, 13));
    let buf = &ed.buffer;
    let m = click_metrics(&ed);
    for scroll_px in [0, 5] {
        let win = Window {
            id: 0,
            buffer: buf.id,
            cursor: 0,
            view: Viewport { viewport_lines: 8, scroll_px: (0, 0, scroll_px), ..Default::default() },
            zoom: 100,
        };
        let doc = doc_rect(pane, RIM, 0);
        let lines = lines_in(m, buf, &win, &set, pane, RIM);
        assert_eq!(lines.iter().map(|l| l.line).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
        for l in &lines {
            assert_eq!((l.band.x, l.band.w), (doc.x, doc.w));
            for y in [l.band.y, l.band.y + l.band.h - 1] {
                let at = offset_at(m, buf, &win, &set, pane, RIM, l.band.x + 1, y);
                assert_eq!(buf.text.char_to_line(at), l.line, "{l:?} at {y}, {scroll_px} px down");
            }
        }
        // Each begins where the one above it ends, and the top one is cut at the edge.
        assert!(lines.windows(2).all(|two| two[0].band.y + two[0].band.h == two[1].band.y));
        assert_eq!((lines[0].band.y, lines[0].band.h), (doc.y, LH - scroll_px));
        // The equation's line is as tall as the equation, and blanks are not text.
        assert_eq!(lines[1].band.h, 3 * LH);
        assert_eq!([lines[0].end, lines[2].end, lines[3].end], [doc.x + 5 * CW, doc.x + 5 * CW, doc.x]);
    }
}

/// A margin moves the text, the click and the terminal's grid together, because
/// all three ask [`doc_rect`], and a margin nothing has asked for is the eight
/// points there always were.
#[test]
fn a_page_margin_moves_the_text_and_the_click_and_the_terminals_grid_together() {
    let mut set = Settings { line_numbers: false, ..Settings::default() };
    let foot = modeline_h(LH, &set);
    assert_eq!(Rim::new(&set, 2.0, foot), Rim { foot, side: 16, top: 16 });
    let pane = Area { x: 0, y: 0, w: 60 * CW, h: 20 * LH };
    let mut ed = Editor::new();
    ed.buffer = Buffer::from_str("one\ntwo\nthree\n");
    ed.settings = set.clone();
    let win = Window {
        id: 0,
        buffer: ed.buffer.id,
        cursor: 0,
        view: Viewport { viewport_lines: 8, ..Default::default() },
        zoom: 100,
    };
    let (small, _) = terminal_grid(CW, LH, Rim::new(&set, 1.0, foot), pane);
    set.look.page_margin = 60;
    let rim = Rim::new(&set, 1.0, foot);
    assert!(rim.side == 60 && rim.top > 8 && rim.top < 60, "{rim:?}");
    let doc = doc_rect(pane, rim, 0);
    assert_eq!((doc.x, doc.w), (60, pane.w - 120));
    let m = click_metrics(&ed);
    let hit = |x, y| offset_at(m, &ed.buffer, &win, &set, pane, rim, x, y);
    assert_eq!(hit(doc.x + 2 * CW + 2, doc.y + LH + 2), ed.buffer.line_start(1) + 2, "the `o` of two");
    assert_eq!(hit(4, doc.y + 2), 0, "out in the margin is the start of its line");
    let (cols, _) = terminal_grid(CW, LH, rim, pane);
    assert_eq!(cols as i32, doc.w / CW);
    assert!(cols < small);
}

/// The selected rows are where the letters are: the pixel a span begins at is one
/// a click answers with the character the selection begins at.
#[test]
fn the_selection_is_drawn_where_a_click_finds_its_letters_and_runs_on_past_the_edge() {
    let set = Settings { line_numbers: false, ..Settings::default() };
    let pane = Area { x: 0, y: 0, w: 40 * CW + 2 * PAD, h: 6 * LH + 2 * PAD };
    let mut ed = Editor::new();
    ed.buffer = Buffer::from_str("let one = 1;\n\n    two\nthree\nfour\nfive\nsix\nseven\n");
    ed.settings = set.clone();
    let (buf, m) = (&ed.buffer, click_metrics(&ed));
    let win = Window {
        id: 0,
        buffer: buf.id,
        cursor: 0,
        view: Viewport { viewport_lines: 4, ..Default::default() },
        zoom: 100,
    };
    let rows = |sel: &[(usize, usize)]| chosen(m, buf, &win, &set, pane, RIM, sel);
    let doc = doc_rect(pane, RIM, 0);
    // From the `o` of one to the `w` of two.
    let (from, to) = (4, buf.line_start(2) + 6);
    let got = rows(&[(from, to)]);
    assert_eq!(got.len(), 3, "{got:?}");
    assert_eq!(got[0].spans, [(doc.x + 4 * CW, doc.x + 13 * CW)], "with the break as a cell");
    assert_eq!(got[1].spans, [(doc.x, doc.x + CW)], "an empty line is not a gap");
    assert_eq!(got[2].spans, [(doc.x, doc.x + 6 * CW)]);
    for (row, at) in [(&got[0], from), (&got[2], buf.line_start(2))] {
        assert_eq!(offset_at(m, buf, &win, &set, pane, RIM, row.spans[0].0 + 1, row.y + 1), at);
    }
    // Each row begins where the last one ended, or a corner is drawn in the middle.
    assert!(got.windows(2).all(|w| w[0].y + w[0].h == w[1].y));
    // Two that touch are one, and two that do not are two.
    assert_eq!(rows(&[(0, 2), (2, 4)])[0].spans, [(doc.x, doc.x + 4 * CW)]);
    assert_eq!(rows(&[(0, 2), (3, 4)])[0].spans.len(), 2);
    // One that goes on below the window has a row more there, so that what is
    // drawn of it has no corners at the edge.
    let all = rows(&[(0, buf.len_chars())]);
    assert!(all.last().unwrap().y >= doc.y + doc.h - LH, "{all:?}");
    assert!(rows(&[]).is_empty());
}

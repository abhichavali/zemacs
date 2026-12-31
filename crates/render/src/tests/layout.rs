//! What a line is laid out as once its overlays have had their say, asked of the
//! one function that answers (`lay_out`), and that a click agrees with it.

use super::*;
use zemacs_core::{Align, EditorCommand, ImagePlace, OverlayEdit, Panel};

fn put(ed: &mut Editor, edits: &[OverlayEdit]) {
    for edit in edits {
        ed.apply(EditorCommand::Overlay(edit.clone()));
    }
}

/// `text`, with an overlay over `range` and the edits `f` makes of it.
fn with(text: &str, range: (usize, usize), f: impl Fn(u64) -> Vec<OverlayEdit>) -> Editor {
    let mut ed = Editor::new();
    ed.buffer = Buffer::from_str(text);
    ed.buffer.line_numbers = Some(false);
    let ov = ed.make_overlay(range.0, range.1);
    put(&mut ed, &f(ov));
    ed
}

fn image(ed: &mut Editor, id: u64, width: u32, height: u32) {
    ed.add_image(id, zemacs_core::Image { width, height, depth: 0, rgba: Vec::new() });
}

/// Rows of each line in a pane `cols` ten-pixel cells wide.
fn rows(ed: &Editor, cols: i32) -> Vec<usize> {
    let m = pane_metrics(ed, 10);
    (0..=ed.buffer.last_line()).map(|l| line_rows(m, &ed.buffer, l, cols * 10, true, 4)).collect()
}

/// An image is as wide as it is drawn, for the wrapping too. Core used to count
/// the characters of the source, so a paragraph with a long equation in it was a
/// row or two taller to the scroll clamp than to the eye.
#[test]
fn a_paragraph_is_wrapped_around_its_equations_and_not_around_their_source() {
    let text = "so $\\left(\\frac{\\alpha}{\\beta}\\right)$, and more\n";
    let end = text.find(',').unwrap();
    let mut ed = with(text, (3, end), |_| vec![]);
    assert_eq!(rows(&ed, 20)[0], 4, "spelled out");
    image(&mut ed, 1, 45, 15);
    let ov = ed.buffer.overlays()[0].id;
    put(&mut ed, &[OverlayEdit::Image(ov, Some(1))]);
    assert_eq!(rows(&ed, 20)[0], 1, "`so `, five cells and `, and more`");

    // It is one word: seven columns hold `so ` and not the picture too, so all of
    // it goes down, with the comma that follows it.
    let m = pane_metrics(&ed, 10);
    let laid = lay_out(m, &ed.buffer, 0, 70, true, 4).unwrap();
    assert_eq!(laid.breaks, [0, 3, 10, 14]);
    assert_eq!(laid.within[0].col, 3);
}

/// `=so $x$ is=` is one string over the whole run, equation and all, so the
/// equation's image was given no cells. It used to be blitted over the front of
/// that string.
#[test]
fn an_image_another_overlay_drew_over_is_not_drawn() {
    let mut ed = with("=so $x$ is= $y$\n", (0, 11), |ov| vec![OverlayEdit::Display(ov, Some("so $x$ is".into()))]);
    image(&mut ed, 1, 30, 10);
    for range in [(4, 7), (12, 15)] {
        let ov = ed.make_overlay(range.0, range.1);
        put(&mut ed, &[OverlayEdit::Image(ov, Some(1))]);
    }
    let laid = lay_out(pane_metrics(&ed, 10), &ed.buffer, 0, 400, true, 4).unwrap();
    assert_eq!(laid.within.iter().map(|p| p.col).collect::<Vec<_>>(), [10]);
}

#[test]
fn a_picture_wider_than_the_text_is_drawn_as_wide_as_the_text() {
    let mut ed = with("[[f.png]]\n", (0, 9), |ov| vec![OverlayEdit::Image(ov, Some(1))]);
    image(&mut ed, 1, 800, 400);
    let laid = lay_out(pane_metrics(&ed, 10), &ed.buffer, 0, 200, true, 4).unwrap();
    assert_eq!((laid.within[0].w, laid.within[0].h), (200, 100));
    assert_eq!(laid.breaks.len(), 1);
}

/// The figure over its caption: the picture has rows of its own, and the text is
/// all still there to be typed in.
#[test]
fn a_picture_over_its_line_takes_rows_and_no_text() {
    for (place, head, foot) in [(ImagePlace::Above, 3, 0), (ImagePlace::Under, 0, 3)] {
        let mut ed = with("A caption\nnext\n", (0, 9), |ov| {
            vec![OverlayEdit::Image(ov, Some(1)), OverlayEdit::Place(ov, place)]
        });
        image(&mut ed, 1, 100, 55);
        let laid = lay_out(pane_metrics(&ed, 10), &ed.buffer, 0, 400, true, 4).unwrap();
        assert_eq!((laid.head, laid.body, laid.foot), (head, 1, foot), "{place:?}");
        assert_eq!(laid.cells.len(), 9);
        assert_eq!(rows(&ed, 40), [4, 1]);
    }
}

#[test]
fn a_hidden_line_has_no_row_and_neither_has_the_first_of_them() {
    // Lines 1 and 2 of four.
    let mut ed = with("a\n#+end\n#+x\nb\n", (2, 11), |ov| vec![OverlayEdit::Hide(ov, Hide::Yes)]);
    assert_eq!(rows(&ed, 40), [1, 0, 0, 1]);
    // Point cannot be on one, whatever put it there.
    ed.apply(EditorCommand::MoveTo(4));
    assert_eq!(ed.buffer.cursor, 12, "the next line that is drawn");
    // With nothing drawn after them it is the line before.
    let mut ed = with("a\n#+end", (2, 7), |ov| vec![OverlayEdit::Hide(ov, Hide::Yes)]);
    ed.apply(EditorCommand::MoveTo(4));
    assert_eq!(ed.buffer.cursor, 0);
}

/// What is typed under the last line of a block is in the block, and under a
/// figure's caption is after the figure: `Hide` says which. The overlay stops
/// short of the last newline, or the new line would be inside it and hidden.
#[test]
fn o_above_a_hidden_line_opens_where_the_line_says_it_belongs() {
    for (hide, want) in [(Hide::Yes, "a\nx\nhid\nb\n"), (Hide::WithAbove, "a\nhid\nx\nb\n")] {
        let mut ed = with("a\nhid\nb\n", (2, 5), |ov| vec![OverlayEdit::Hide(ov, hide)]);
        for key in [zemacs_core::Key::Char('o'), zemacs_core::Key::Char('x')] {
            for cmd in ed.handle_key(key) {
                ed.apply(cmd);
            }
        }
        assert_eq!(ed.buffer.text.to_string(), want, "{hide:?}");
    }
}

/// Backspace at the start of the line after a block goes back into the block. It
/// would have joined the line to an `#+end_quote` nobody can see.
#[test]
fn backspace_does_not_reach_into_a_hidden_line() {
    let mut ed = with("a\nhid\nb\n", (2, 6), |ov| vec![OverlayEdit::Hide(ov, Hide::Yes)]);
    ed.apply(EditorCommand::MoveTo(6));
    ed.apply(EditorCommand::SetMode(Mode::Insert));
    for (key, want) in [(zemacs_core::Key::Backspace, 1), (zemacs_core::Key::Delete, 1)] {
        for cmd in ed.handle_key(key) {
            ed.apply(cmd);
        }
        assert_eq!(ed.buffer.text.to_string(), "a\nhid\nb\n");
        assert_eq!(ed.buffer.cursor, want);
    }
}

#[test]
fn a_box_has_air_on_both_sides_of_its_text() {
    let ed = with("some words in a box\n", (0, 19), |ov| {
        vec![OverlayEdit::Panel(ov, Some(Panel { face: HlKind::Accent, bar: true }))]
    });
    let laid = lay_out(pane_metrics(&ed, 10), &ed.buffer, 0, 200, true, 4).unwrap();
    assert_eq!((laid.b.indent, laid.b.cols), (20, 16));
    assert_eq!(laid.breaks.len(), 2, "sixteen columns do not hold nineteen characters");
}

#[test]
fn a_line_is_centred_by_the_pixel_and_a_click_on_it_agrees() {
    let mut ed = with("  title\n", (0, 7), |ov| vec![OverlayEdit::Align(ov, Some(Align::Center))]);
    {
        // Five cells in forty: 175 to the left, less the two blanks in front.
        let laid = lay_out(pane_metrics(&ed, 10), &ed.buffer, 0, 400, true, 4).unwrap();
        assert_eq!(laid.shift(0), 155);
    }
    let set = Settings { line_numbers: false, ..Settings::default() };
    let pane = Area { x: 0, y: 0, w: 41 * CW, h: 9 * LH + 2 * PAD };
    let doc = doc_rect(pane, STATUS, 0);
    let m = click_metrics(&ed);
    let shift = lay_out(m, &ed.buffer, 0, doc.w, true, 4).unwrap().shift(0);
    let win = Window { id: 0, buffer: ed.buffer.id, cursor: 0, view: Viewport::default(), zoom: 100 };
    let x = doc.x + shift + 4 * CW + CW / 2;
    assert_eq!(offset_at(m, &ed.buffer, &win, &set, pane, STATUS, x, doc.y + 2), 4, "the `t` in the middle");

    // To the right, a picture ends on the margin, not in the last cell of it.
    image(&mut ed, 1, 33, 12);
    let ov = ed.buffer.overlays()[0].id;
    put(&mut ed, &[OverlayEdit::Image(ov, Some(1)), OverlayEdit::Align(ov, Some(Align::Right))]);
    let laid = lay_out(pane_metrics(&ed, 10), &ed.buffer, 0, 400, true, 4).unwrap();
    assert_eq!(laid.shift(0) + 33, 400);
}

/// Two overlays want the same cells, and the one that matters says so rather than
/// having to be made last.
#[test]
fn a_higher_priority_wins_over_a_newer_overlay() {
    let mut ed = with("* Title\n", (0, 2), |ov| {
        vec![OverlayEdit::Display(ov, Some("1.2 ".into())), OverlayEdit::Priority(ov, 10)]
    });
    let newer = ed.make_overlay(0, 1);
    put(&mut ed, &[OverlayEdit::Display(newer, Some("@".into()))]);
    let laid = lay_out(pane_metrics(&ed, 10), &ed.buffer, 0, 400, true, 4).unwrap();
    assert_eq!(laid.cells.iter().map(|c| c.0).collect::<String>(), "1.2 Title");
}

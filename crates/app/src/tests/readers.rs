//! What the image is told: the after-edit delta and the point-moved report.

use super::*;

// --- the after-edit delta ------------------------------------------------

fn typing(editor: &mut Editor, s: &str) {
    editor.apply(EditorCommand::InsertText(s.into()));
}

/// A keystroke reaches the image as the edit it was, with the text it put
/// there — not as three offsets the hook would have to read back.
#[test]
fn a_keystroke_reaches_lisp_as_a_range_and_the_text_that_now_fills_it() {
    let mut editor = Editor::new();
    editor.load("abc", None, None);
    let mut told = None;
    // The first look has no watermark, so it is a resync: `nil` for what
    // the image had, because the app cannot know, and `nil` for the text —
    // the whole buffer is on the other side of a primitive, not in a form
    // the reader has to swallow first.
    let form = after_edit_form(&editor, &mut told).expect("a first look always reports");
    assert!(form.contains("(funcall h 0 nil 3 nil)"), "{form}");

    editor.apply(EditorCommand::MoveTo(1));
    typing(&mut editor, "XY");
    let form = after_edit_form(&editor, &mut told).expect("an insert is an edit");
    assert!(form.contains("(funcall h 1 1 3 \"XY\")"), "{form}");
    assert_eq!(editor.buffer.text.to_string(), "aXYbc");
}

/// The revision moves for reasons that are not edits. Reporting those would
/// cost a `didChange` per minor-mode toggle and per language change.
#[test]
fn a_revision_that_moved_without_the_text_reaches_lisp_as_silence() {
    let mut editor = Editor::new();
    editor.load("(defun f () 1)", None, None);
    let mut told = None;
    after_edit_form(&editor, &mut told);
    editor.apply(EditorCommand::SetLanguage(Some("lisp".into())));
    assert_eq!(after_edit_form(&editor, &mut told), None);
}

/// Switching buffers is not an edit to either of them, so the image is told
/// to start again rather than handed offsets into the wrong document.
#[test]
fn a_buffer_switch_reports_a_resync_rather_than_the_other_buffer_s_edits() {
    let mut editor = Editor::new();
    editor.load("first", None, None);
    let mut told = None;
    after_edit_form(&editor, &mut told);
    editor.create_buffer("*second*".into());
    typing(&mut editor, "hi");
    let form = after_edit_form(&editor, &mut told).expect("a new document is news");
    assert!(form.contains("(funcall h 0 nil 2 nil)"), "{form}");
}

/// The text is escaped for CL's reader, not Rust's. `\n` inside a Common
/// Lisp string literal reads as the character `n`, so a newline has to go
/// through as itself — which is what makes this worth a test rather than a
/// `{:?}`.
#[test]
fn the_text_crosses_as_a_common_lisp_string_and_not_a_rust_debug_one() {
    let mut editor = Editor::new();
    editor.load("", None, None);
    let mut told = None;
    after_edit_form(&editor, &mut told);
    typing(&mut editor, "a\"b\\c\nd");
    let form = after_edit_form(&editor, &mut told).unwrap();
    assert!(form.contains("\"a\\\"b\\\\c\nd\""), "{form}");
}

// --- the point-moved report ----------------------------------------------

/// Offset 0 is where every buffer starts, so a switch between two of them
/// moves point without moving the number — and an offset alone cannot tell
/// the difference. Before the buffer travelled with it this was silence, and
/// anything that re-renders on point (the equation preview, org-appear,
/// show-paren) went on describing the buffer you had left.
///
/// The order is asserted too, because a config may well have both hooks:
/// core queues `buffer-switch-hook` from the switch itself and this appends
/// after it, so the mode's global settings are re-resolved before anything
/// re-renders against them.
#[test]
fn a_switch_between_two_buffers_at_the_same_offset_still_moves_point() {
    let mut editor = Editor::new();
    editor.load("first", None, None);
    let first = editor.buffer.id;
    let mut last = None;
    queue_point_moved(&mut editor, &mut last);

    editor.create_buffer("*second*".into());
    queue_point_moved(&mut editor, &mut last);
    editor.pending_hooks.clear();

    // Back to a buffer that never moved off 0 either, from one that is
    // still sitting on it. Nothing about the *number* has changed since the
    // last report; everything about the text under it has.
    editor.switch_buffer_id(first);
    assert_eq!(editor.buffer.cursor, 0, "both have to be at 0 or this tests nothing");
    queue_point_moved(&mut editor, &mut last);
    assert_eq!(editor.pending_hooks, ["buffer-switch-hook", "point-moved-hook"]);

    // ...and the frame after, with nothing touched, is silent — the pair is
    // a watermark, not a "always report on a switch" flag.
    editor.pending_hooks.clear();
    queue_point_moved(&mut editor, &mut last);
    assert!(editor.pending_hooks.is_empty(), "{:?}", editor.pending_hooks);
}

/// Typing asks for one frame, not one for the letter and one for the parse of
/// it: the colours moved with the text, and the parse says the same. When it
/// says something else it is drawn, which is the half that must not be lost.
#[test]
fn a_parse_that_agrees_with_the_screen_asks_for_no_frame() {
    let mut ed = Editor::new();
    ed.load("def name(a):\n    return a  # note\n", Some("/tmp/frames.py".into()), Some("python".into()));
    // The answer to the text as it is now, and whether it asked for a frame.
    let parse = |ed: &mut Editor| {
        let was = ed.generation;
        let spans = zemacs_syntax::highlight("python", &ed.buffer.text.to_string());
        let (buffer, seen) = (ed.buffer.id, ed.buffer.change_count());
        adopt_parse(ed, zemacs_syntax::Done { buffer, seen, lang: "python".into(), spans: spans.clone(), defs: None });
        assert_eq!(ed.buffer.highlights, spans);
        ed.generation != was
    };
    assert!(parse(&mut ed), "the file arrives grey, and its colours are news");
    let at = |ed: &Editor, what: &str| ed.buffer.text.to_string().find(what).unwrap();

    // A letter in a name, a word in a comment, a blank line: all as drawn.
    for (before, text) in [("me(a)", "x"), ("note", "a "), ("    return", "\n")] {
        ed.apply(EditorCommand::InsertAt(at(&ed, before), text.into()));
        assert!(!parse(&mut ed), "{text:?} before {before:?} was drawn right the first time");
    }
    // Commenting the line out is not: the keyword on it is a comment now.
    ed.apply(EditorCommand::InsertAt(at(&ed, "return"), "# ".into()));
    assert!(parse(&mut ed), "the line changed colour and nobody would have seen it");
}

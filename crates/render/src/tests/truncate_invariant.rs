//! `truncate` and `wrap_text` never exceed their budget; the notice fits its
//! window.

use super::*;

/// `draw_segments` subtracts `str_cells(truncate(s, left))` from `left`, so
/// truncate must never answer something wider than it was asked for. A
/// `usize` underflow here is a panic in a release-mode editor, not a wrong
/// pixel — and the modeline is where it bites, because that is the one strip
/// whose text is arbitrary and whose width runs out.
#[test]
fn truncate_never_exceeds_its_budget() {
    let cases = [
        "", "a", "ab", "abc", "…", "……", "漢", "漢字", "漢字漢字",
        "e\u{301}", "e\u{301}e\u{301}e\u{301}", "a\u{301}漢b",
        "very long modeline segment that will certainly not fit",
        "linear-algebra.org", "*tutor-lisp*", "\t\ta", "\u{0}\u{1}a",
        "🙂", "🙂🙂🙂", "a🙂漢e\u{301}…",
    ];
    for s in cases {
        for n in 0..12usize {
            let out = truncate(s, n);
            assert!(
                str_cells(&out) <= n,
                "truncate({s:?}, {n}) = {out:?} is {} cells, over budget",
                str_cells(&out)
            );
        }
    }
}

/// The hover box's line breaking, which is the only loop in that surface and
/// the only part of it that can be wrong without being invisible: a row over
/// budget draws off the right edge of a box already sized against these
/// answers.
#[test]
fn wrapped_prose_never_exceeds_the_box() {
    let cases = [
        "",
        "short",
        "error: expected `;`, found `}` [probe]",
        // The case the box exists for: one long word, which cannot be broken
        // between and must not be allowed to widen anything.
        "/a/very/long/path/that/is/one/word/with/no/spaces/in/it/at/all.rs",
        "two\nparagraphs\n\nwith a gap",
        "漢字 漢字漢字 a🙂b",
        "   leading and trailing   ",
    ];
    for s in cases {
        for cols in 1..24usize {
            for row in wrap_text(s, cols) {
                assert!(
                    str_cells(&row) <= cols,
                    "wrap_text({s:?}, {cols}) produced {row:?}, {} cells",
                    str_cells(&row),
                );
            }
        }
    }
    // Nothing is dropped, and a blank line survives as one — the only
    // vertical punctuation the box has.
    assert_eq!(wrap_text("a b c", 3), ["a b", "c"]);
    // Code keeps its left edge, on the rows it wraps to as well.
    assert_eq!(wrap_text("if x:\n    a b\n\tc", 7), ["if x:", "   a b", "   c"]);
    assert_eq!(wrap_text("  one two", 6), ["  one", "  two"]);
    assert_eq!(wrap_text("one\n\ntwo", 40), ["one", "", "two"]);
}

/// The notice never reaches the modeline, is capped, and gives up rather
/// than drawing a negative box in a window too short for it.
#[test]
fn the_notice_stays_above_the_modeline_and_caps_its_height() {
    let (w, h, status_h, cw, lh) = (1200, 800, 30, 10, 24);
    let b = notice_box(200, 100, w, h, status_h, cw, lh);
    assert_eq!(b.rows, NOTICE_ROWS);
    assert!(b.y + b.h <= h - status_h);
    assert!(b.x + b.w <= w && b.x >= 0);
    assert_eq!(b.w, NOTICE_COLS as i32 * cw + 2 * PAD);
    assert_eq!(notice_box(5, 3, w, h, status_h, cw, lh).rows, 3);
    assert_eq!(notice_box(5, 3, w, 40, status_h, cw, lh).rows, 0);
}

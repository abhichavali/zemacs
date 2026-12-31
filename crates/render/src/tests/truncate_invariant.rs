//! `truncate` never exceeds its budget.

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

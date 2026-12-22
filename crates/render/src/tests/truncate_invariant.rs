//! `truncate` and `wrap_text` never exceed their budget; the notice and the
//! dashboard fit their window.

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

/// The theme's picture outlasts the standard banner, the footer and the gaps,
/// keeps its tagline, and still goes before a menu row does.
#[test]
fn a_short_dashboard_keeps_the_themes_picture_longer_than_the_banner() {
    let item = Dash::Item { key: 'x', label: "l".into(), hint: String::new(), selected: true };
    let rows = vec![
        Dash::Tagline("t".into()),
        Dash::Banner("b".into()),
        Dash::Blank,
        Dash::Heading("START"),
        item.clone(),
        item,
        Dash::Blank,
        Dash::Footer("f".into()),
    ];
    let has = |r: &[Dash], f: fn(&Dash) -> bool| r.iter().any(f);
    // Eight rows, the picture's four and the blank one under it.
    assert_eq!(dashboard_fit_art(rows.clone(), 4, 13), (rows.clone(), 4));
    let (r, art) = dashboard_fit_art(rows.clone(), 4, 12);
    assert!(art == 4 && !has(&r, |r| matches!(r, Dash::Banner(_))));
    let (r, art) = dashboard_fit_art(rows.clone(), 4, 9);
    assert!(art == 4 && r.len() == 4 && has(&r, |r| matches!(r, Dash::Tagline(_))));
    // No room for it at all: the menu is whole.
    let (r, art) = dashboard_fit_art(rows, 4, 3);
    assert_eq!((r.len(), art), (3, 0));
}

/// A full-screen scene leaves the menu whole and readable: inside the pane, a
/// clear margin round it, room above it to play in, and no stage at all in a
/// pane where that cannot be had.
#[test]
fn a_full_screen_scene_goes_round_the_menu() {
    let item = Dash::Item { key: 'x', label: "a label".into(), hint: "SPC x".into(), selected: true };
    let mut rows = vec![Dash::Tagline("a tagline wider than every row of the menu".into())];
    rows.push(Dash::Banner("b".into()));
    rows.extend([Dash::Blank, Dash::Heading("START")]);
    rows.extend(std::iter::repeat_n(item, 9));
    rows.push(Dash::Footer("f".into()));
    for (cols, fit) in [(60, 20), (110, 29), (200, 58), (61, 21)] {
        let (kept, stage, top) = Stage::new(&rows, cols, fit).unwrap();
        assert_eq!(kept.len(), 12, "the banner and the footer went and nothing else");
        let m = stage.menu;
        assert!(m.y < top && top + kept.len() < fit && m.y + m.h <= fit, "{stage:?} {top}");
        assert!(m.w >= 42 + 4 && m.x + m.w <= cols, "{stage:?}");
        assert!(top >= 7, "{fit} rows leave {top} above the menu");
    }
    assert!(Stage::new(&rows, 59, 40).is_none());
    assert!(Stage::new(&rows, 100, 19).is_none());
    // More rows than fit: the menu is windowed, and still inside.
    rows.extend(std::iter::repeat_n(Dash::Blank, 1));
    rows.splice(3..3, std::iter::repeat_n(rows[5].clone(), 30));
    let (kept, stage, top) = Stage::new(&rows, 80, 20).unwrap();
    assert!(top + kept.len() < 20 && stage.menu.y + stage.menu.h <= 20, "{stage:?} {top} {}", kept.len());
}

/// A short window sheds the logo, the gaps, the banner and the footer, in
/// that order, before it loses a single menu row — and when even the menu
/// does not fit, the selection is the row that stays.
#[test]
fn a_short_dashboard_drops_decoration_before_the_menu() {
    let item = |selected| Dash::Item {
        key: 'x',
        label: "l".into(),
        hint: String::new(),
        selected,
    };
    let rows = vec![
        Dash::Banner("b1".into()),
        Dash::Banner(String::new()),
        Dash::Banner("b2".into()),
        Dash::Blank,
        Dash::Heading("START"),
        item(false),
        item(false),
        item(true),
        Dash::Blank,
        Dash::Footer("f".into()),
    ];
    let menu = |r: &[Dash]| {
        r.iter().filter(|r| matches!(r, Dash::Item { .. } | Dash::Heading(_))).count()
    };
    // Room for everything: nothing changes.
    assert_eq!(dashboard_fit(rows.clone(), 3, 14), (rows.clone(), 3));
    // Room for the text but not the logo.
    assert_eq!(dashboard_fit(rows.clone(), 3, 10), (rows.clone(), 0));
    // Gaps go (the banner's empty line with them), then the banner, then
    // the footer; the menu is whole each time.
    let (r, _) = dashboard_fit(rows.clone(), 3, 7);
    assert_eq!(r.len(), 7);
    assert_eq!(menu(&r), 4);
    assert_eq!(r.iter().filter(|r| matches!(r, Dash::Banner(_))).count(), 2);
    let (r, _) = dashboard_fit(rows.clone(), 0, 5);
    assert!(r.iter().all(|r| !matches!(r, Dash::Banner(_))) && menu(&r) == 4);
    let (r, _) = dashboard_fit(rows.clone(), 0, 4);
    assert_eq!(r.len(), 4);
    assert_eq!(menu(&r), 4);
    // Two rows: a window that ends on the selection.
    let (r, _) = dashboard_fit(rows, 0, 2);
    assert_eq!(r.len(), 2);
    assert!(matches!(r[1], Dash::Item { selected: true, .. }));
}

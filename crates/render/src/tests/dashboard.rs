//! The dashboard: what is dropped when there is no room, the two sections beside each
//! other, and the cells a full-screen scene is told the menu keeps.

use super::*;

fn item(selected: bool) -> Dash {
    Dash::Item { key: 'x', label: "l".into(), hint: String::new(), file: false, nth: 0, selected }
}

/// Every row one high, so that a room is a number of rows.
fn one(_: &Dash) -> i32 {
    1
}

fn count(rows: &[Dash], f: fn(&Dash) -> bool) -> usize {
    rows.iter().filter(|r| f(r)).count()
}

/// The theme's picture outlasts the standard banner, the footer and the gaps,
/// keeps its tagline, and still goes before a menu row does.
#[test]
fn a_short_dashboard_keeps_the_themes_picture_longer_than_the_banner() {
    let rows = vec![
        Dash::Tagline("t".into()),
        Dash::Banner("b".into()),
        Dash::Blank,
        Dash::Heading("Start"),
        item(true),
        item(false),
        Dash::Blank,
        Dash::Footer("f".into()),
    ];
    // Eight rows and the picture's five, the gap under it among them.
    let fit = |room| fit_menu(rows.clone(), 5, true, room, false, one);
    assert_eq!(fit(13), Fit { rows: rows.clone(), over: 5, beside: false });
    let f = fit(12);
    assert!(f.over == 5 && count(&f.rows, |r| matches!(r, Dash::Banner(_))) == 0);
    let f = fit(9);
    assert!(f.over == 5 && f.rows.len() == 4 && count(&f.rows, |r| matches!(r, Dash::Tagline(_))) == 1);
    // No room for it at all: the menu is whole.
    let f = fit(3);
    assert_eq!((f.rows.len(), f.over), (3, 0));
}

/// A short window sheds the logo, the gaps, the banner and the footer, in
/// that order, before it loses a single menu row — and when even the menu
/// does not fit, the selection is the row that stays.
#[test]
fn a_short_dashboard_drops_decoration_before_the_menu() {
    let rows = vec![
        Dash::Banner("b1".into()),
        Dash::Banner(String::new()),
        Dash::Banner("b2".into()),
        Dash::Blank,
        Dash::Heading("Start"),
        item(false),
        item(false),
        item(true),
        Dash::Blank,
        Dash::Footer("f".into()),
    ];
    let menu = |f: &Fit| count(&f.rows, |r| matches!(r, Dash::Item { .. } | Dash::Heading(_)));
    let fit = |over, room| fit_menu(rows.clone(), over, false, room, false, one);
    // Room for everything: nothing changes.
    assert_eq!(fit(4, 14), Fit { rows: rows.clone(), over: 4, beside: false });
    // Room for the text but not the logo.
    assert_eq!(fit(4, 10), Fit { rows: rows.clone(), over: 0, beside: false });
    // Gaps go (the banner's empty line with them), then the banner, then
    // the footer; the menu is whole each time.
    let f = fit(4, 7);
    assert_eq!((f.rows.len(), menu(&f)), (7, 4));
    assert_eq!(count(&f.rows, |r| matches!(r, Dash::Banner(_))), 2);
    let f = fit(0, 5);
    assert!(count(&f.rows, |r| matches!(r, Dash::Banner(_))) == 0 && menu(&f) == 4);
    let f = fit(0, 4);
    assert_eq!((f.rows.len(), menu(&f)), (4, 4));
    // Two rows: a window that ends on the selection.
    let f = fit(0, 2);
    assert_eq!(f.rows.len(), 2);
    assert!(matches!(f.rows[1], Dash::Item { selected: true, .. }));
    // No room at all is no reason to divide by it.
    assert_eq!(fit(4, 0).rows.len(), 1);
}

/// With recent files the menu is two lists. Beside each other they are half as tall,
/// and that is tried before anything is given up.
#[test]
fn two_sections_go_beside_each_other_before_anything_is_dropped() {
    let mut rows = vec![Dash::Tagline("t".into()), Dash::Blank, Dash::Heading("Recent")];
    rows.extend([item(true), item(false), Dash::Blank, Dash::Heading("Start")]);
    rows.extend([item(false), item(false), item(false), Dash::Blank, Dash::Footer("f".into())]);
    let fit = |room, beside| fit_menu(rows.clone(), 3, true, room, beside, one);
    assert!(!fit(15, true).beside, "one under the other where there is the room");
    let f = fit(11, true);
    assert_eq!((f.beside, f.over, f.rows.len()), (true, 3, rows.len()));
    assert!(!fit(11, false).beside, "a narrow window has one column whatever it costs");

    // Both start on one row, under what they share; the footer is under the longer.
    let (set, h) = set_rows(rows, true, one);
    let at = |f: &dyn Fn(&Dash) -> bool| set.iter().find(|(r, ..)| f(r)).map(|&(_, column, y)| (column, y));
    assert_eq!(at(&|r| matches!(r, Dash::Heading("Recent"))), Some((0, 2)));
    assert_eq!(at(&|r| matches!(r, Dash::Heading("Start"))), Some((1, 2)));
    assert_eq!(at(&|r| matches!(r, Dash::Footer(_))), Some((0, 7)));
    assert_eq!(h, 8);
}

/// A full-screen scene leaves the menu whole and inside the pane, with room above it
/// to play in and a clear row under it, and no stage at all in a pane where that
/// cannot be had.
#[test]
fn a_full_screen_scene_goes_round_the_menu() {
    for (cols, rows, menu) in [(60, 20, (46, 14)), (110, 29, (38, 12)), (200, 58, (76, 14)), (61, 21, (90, 40))] {
        let stage = Stage::new(cols, rows, menu);
        let m = stage.menu;
        assert!(m.w == menu.0.min(cols) && m.x + m.w <= cols, "{stage:?}");
        assert!(m.y + m.h < rows, "{stage:?}");
        assert!(m.y >= 11 || m.y + m.h == rows - 1, "{stage:?} could have left the scene more");
    }
    assert!(Stage::fits(60, 20) && !Stage::fits(59, 40) && !Stage::fits(100, 19));
}

/// A banner drawn with characters keeps to the grid it was drawn on; one that says
/// something is set as words are.
#[test]
fn a_banner_is_a_picture_or_it_is_words() {
    for art in ["███╗  ██╗", "╔═╗", "  /\\_/\\", " | |__| |"] {
        assert!(is_picture(art), "{art}");
    }
    for words in ["a common lisp machine that edits text", ";; (eq 'code 'data)", "(ecl 26.5.5) on darwin", "", "日本語"] {
        assert!(!is_picture(words), "{words}");
    }
}

/// The last line loses whole things from its front, and is not there at all sooner
/// than cut: "j/k to m" helps nobody.
#[test]
fn the_last_line_keeps_what_it_says_last_or_says_nothing() {
    let line = "~/.zemacs.d/init.lisp · software · j/k to move, RET to open";
    let in_ = |w: usize| foot_that_fits(line, |s| s.chars().count() <= w);
    assert_eq!(in_(80), line);
    assert_eq!(in_(40), "software · j/k to move, RET to open");
    assert_eq!(in_(30), "j/k to move, RET to open");
    assert_eq!(in_(20), "");
}

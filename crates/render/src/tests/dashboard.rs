//! The dashboard: what is dropped when there is no room, the two sections beside each
//! other, and the cells a full-screen scene is told the menu keeps. Then the same menu
//! set as text: how wide it is, what goes at the end of a row, and a picture in a narrow
//! pane.

use super::*;
use crate::dashboard_text::*;
use zemacs_core::dashboard::ART_SIZE;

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
    let fit = |room| fit_menu(rows.clone(), 5, true, false, room, false, one);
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
    let fit = |over, room| fit_menu(rows.clone(), over, false, false, room, false, one);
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
    let fit = |room, beside| fit_menu(rows.clone(), 3, true, false, room, beside, one);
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

/// Set as text, a gap is a whole row, and the last thing to go: without them a picture, a
/// line of prose and two lists are one heap. The cheap one is that under the picture, and
/// the line there is then its caption.
#[test]
fn a_dashboard_of_text_keeps_its_gaps_longer_than_its_prose() {
    let mut rows = vec![Dash::Tagline("t".into()), Dash::Banner("b".into()), Dash::Blank, Dash::Heading("Recent")];
    rows.extend([item(true), item(false), Dash::Blank, Dash::Heading("Start"), item(false)]);
    rows.extend([Dash::Blank, Dash::Footer("f".into())]);
    let fit = |over, room| fit_menu(rows.clone(), over, true, true, room, false, one);
    let blanks = |f: &Fit| count(&f.rows, |r| matches!(r, Dash::Blank));
    let tagline = |f: &Fit| count(&f.rows, |r| matches!(r, Dash::Tagline(_)));
    // Eleven rows, and a picture of four with the gap under it.
    assert_eq!(fit(4, 15), Fit { rows: rows.clone(), over: 4, beside: false });
    // The banner, then the footer and the gap that was over it.
    assert_eq!((fit(4, 14).rows.len(), fit(4, 12).rows.len()), (10, 8));
    // The picture's own gap, then the tagline, and the picture is there with all of the
    // menu and both of its gaps.
    let f = fit(4, 11);
    assert_eq!((f.over, f.rows.len(), tagline(&f), blanks(&f)), (3, 8, 1, 2));
    let f = fit(4, 10);
    assert_eq!((f.over, f.rows.len(), tagline(&f), blanks(&f)), (3, 7, 0, 2));
    // Then the picture, and what it had pushed out is back as far as it goes.
    let f = fit(4, 9);
    assert_eq!((f.over, f.rows.len(), tagline(&f), blanks(&f)), (0, 8, 1, 2));
    let f = fit(4, 6);
    assert_eq!((f.rows.len(), tagline(&f), blanks(&f)), (6, 0, 1));
    assert_eq!(blanks(&fit(4, 5)), 0);
}

fn row(label: &str, hint: &str, file: bool) -> Dash {
    Dash::Item { key: 'x', label: label.into(), hint: hint.into(), file, nth: 0, selected: false }
}

/// A menu of text is whole cells wide and never wider than it may be: as wide as the
/// picture it is under, and only as wide as it has to be where a scene goes round it.
#[test]
fn a_menu_of_text_lines_up_with_the_picture_and_leaves_a_scene_its_room() {
    let fit = |beside| Fit {
        rows: vec![
            Dash::Tagline("about this long".into()),
            Dash::Heading("Recent"),
            row("main.rs", "~/Code/somewhere/quite/deep/in/a/tree/src", true),
            Dash::Heading("Start"),
            row("Reload configuration", "SPC h r", false),
        ],
        over: 0,
        beside,
    };
    let (w, h) = (10, 20);
    let cells = |m: &Menu| (m.column / w, m.w / w);
    let under = text_menu(fit(false), false, 1000, (w, h));
    // And one of the bar either side is the picture's width.
    assert_eq!(cells(&under), (ART_SIZE.0 as i32 - 2, ART_SIZE.0 as i32 - 2));
    let round = text_menu(fit(false), true, 1000, (w, h));
    assert_eq!(cells(&round), (4 + 20 + 4 + 7, 4 + 20 + 4 + 7));
    let two = text_menu(fit(true), false, 1000, (w, h));
    assert_eq!((two.columns, cells(&two)), (2, (35, 35 * 2 + 4)));
    assert_eq!(two.h, 3 * h, "one list beside the other, under the tagline");
    for wide in [0, 9, 10, 255, 300, 799] {
        for (round, beside) in [(false, false), (true, false), (false, true)] {
            let m = text_menu(fit(beside), round, wide, (w, h));
            assert!(m.w <= wide && m.w % w == 0 && m.column % w == 0, "{wide}");
            assert!(m.columns * m.column <= wide, "{wide}");
        }
    }
}

/// The far end of a row has the whole of something or nothing: keys, which cut short are
/// other keys, or the end of a path, from a name on.
#[test]
fn the_far_end_of_a_row_is_whole_or_not_there() {
    assert_eq!(far_end("Quit", "SPC q q", false, 17), "SPC q q");
    assert_eq!(far_end("Quit", "SPC q q", false, 16), "");
    let path = "~/Code/zemacs/crates/render/src";
    let in_ = |room: usize| far_end("a.rs", path, true, 10 + room);
    assert_eq!(in_(31), path);
    assert_eq!(in_(30), "…/zemacs/crates/render/src");
    assert_eq!(in_(25), "…/crates/render/src");
    assert_eq!(in_(6), "…/src");
    assert_eq!(in_(4), "", "three letters of a name are not worth saying");
    // Only the last name, where not even that fits.
    assert_eq!(path_that_fits("~/03-boundary-layers", |s| s.chars().count() <= 10), "…ry-layers");
    // One that came here cut already is not cut twice.
    assert_eq!(path_that_fits("…/deep/in/a/tree", |s| s.chars().count() <= 10), "…/a/tree");
}

/// A pane too narrow for a picture has none sooner than half of one. Ground and sky run
/// off their canvas anyway, and may lose a little more of it.
#[test]
fn a_picture_is_whole_or_it_is_not_there() {
    let full = Some((0, ART_SIZE.0));
    assert_eq!(picture_col(full, 100, 0), Some(22));
    assert_eq!(picture_col(Some((10, 20)), 100, 0), Some(22), "where its canvas is, if that fits");
    // Something in the middle of it: centred by itself, over the margins if it has to be.
    let thing = Some((7, 49));
    assert_eq!(picture_col(thing, 42, 0), Some(-7));
    assert_eq!(picture_col(thing, 41, 0), None);
    assert_eq!(picture_col(thing, 40, 1), Some(-8));
    assert_eq!(picture_col(full, 49, 0), Some(-4));
    assert_eq!(picture_col(full, 48, 0), None);
    // Nothing of it has come yet: as if it were all there.
    assert_eq!((picture_col(None, 56, 0), picture_col(None, 40, 0)), (Some(0), None));
}

/// Prose in a narrow pane goes on on another line, of about the same length as the first;
/// a banner made of characters cannot, and goes.
#[test]
fn prose_wraps_evenly_and_a_drawn_banner_does_not() {
    let lines = |rows: Vec<Dash>, cols| -> Vec<String> {
        let words = |r| match r {
            Dash::Tagline(s) | Dash::Banner(s) => s,
            other => format!("{other:?}"),
        };
        prose_in(rows, cols).into_iter().map(words).collect()
    };
    let tagline = || vec![Dash::Tagline("the cursor has been awake since 1978".into())];
    assert_eq!(lines(tagline(), 38), ["the cursor has been awake since 1978"]);
    assert_eq!(lines(tagline(), 36), ["the cursor has been", "awake since 1978"]);
    let banner = || vec![Dash::Banner("╔══════════╗".into()), Dash::Banner("a lisp".into()), Dash::Blank];
    assert_eq!(lines(banner(), 12), ["╔══════════╗", "a lisp", "Blank"]);
    assert_eq!(lines(banner(), 11), ["a lisp", "Blank"]);
    assert_eq!(lines(vec![Dash::Blank, Dash::Heading("Start")], 30).len(), 1, "no gap over nothing");
}

/// The chosen row is in the accent where that can be read on a tint of itself, and in the
/// text's colour where it cannot.
#[test]
fn a_pale_accent_does_not_hide_the_chosen_row() {
    let (white, ink) = ([1.0; 3], [0.3, 0.3, 0.35]);
    for (hue, read) in [([0.0, 0.2, 0.8], true), ([1.0, 0.67, 0.2], false)] {
        assert_eq!(read_on(hue, mix(white, hue, 0.18), ink), if read { hue } else { ink });
    }
}

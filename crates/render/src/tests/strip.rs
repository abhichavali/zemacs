//! The modeline's arithmetic: that it is the text's own grid, what a narrow window drops,
//! that a click names what is drawn under it, and how tall a strip is.

use super::*;
use zemacs_core::look::ModelineStyle;

fn part(template: &'static str, text: &str) -> Piece<'static> {
    Piece::new(template, modeline::Segment { text: text.into(), ..Default::default() })
}

/// The shipped strip, as it is for a file that is not saved.
fn shipped() -> (Vec<Piece<'static>>, Vec<Piece<'static>>) {
    let left = [(" %m ", " NORMAL "), ("  %b", "  main.rs"), (" %+", " ●"), ("  %s", "  wrote 12 lines")];
    let right = [("%P  ", "rw-r--r--  "), ("%M  ", "Rust  "), ("%l:%c ", "12:40 "), ("  %p ", "  45% ")];
    let all = |side: &[(&'static str, &str)]| side.iter().map(|(t, s)| part(t, s)).collect();
    (all(&left), all(&right))
}

/// In `cols` cells of ten pixels, from a margin of eight.
fn laid(cols: i32) -> Vec<Piece<'static>> {
    let (left, right) = shipped();
    lay_strip(left, right, 8, cols * CW, CW)
}

fn templates(parts: &[Piece]) -> String {
    parts.iter().map(|p| p.template.trim()).collect::<Vec<_>>().join(" ")
}

/// Every blank of a template is a cell, a block's own at its ends with them, and the two
/// groups are at the two ends whatever is between them.
#[test]
fn a_strip_is_laid_on_the_texts_own_cells() {
    let parts = laid(100);
    assert_eq!(templates(&parts), "%m %b %+ %s %P %M %l:%c %p");
    let cells: Vec<_> = parts.iter().map(|p| (p.span(CW).0 - 8) / CW).collect();
    assert_eq!(cells, [0, 8, 17, 19, 71, 82, 88, 94]);
    assert!(parts.iter().all(|p| (p.span(CW).0 - 8) % CW == 0));
    for side in [&parts[..4], &parts[4..]] {
        for two in side.windows(2) {
            let (x, w) = two[0].span(CW);
            assert_eq!(x + w, two[1].span(CW).0, "{two:?}");
        }
    }
    let (x, w) = parts[7].span(CW);
    assert_eq!(x + w, 8 + 100 * CW, "the position ends the strip");
    // The words of a block are a cell in from its edge.
    assert_eq!((parts[0].x, parts[0].words(CW)), (8 + CW, 8 + CW));
}

/// As a window narrows its strip loses whole parts, the least useful first, and what
/// is left never runs into its neighbour or out of the window.
#[test]
fn a_narrow_strip_drops_the_least_useful_part_whole() {
    for cols in 0..=90 {
        let parts = laid(cols);
        assert!(!parts.is_empty(), "a strip that says nothing at {cols}");
        for two in parts.windows(2) {
            let (x, w) = two[0].span(CW);
            assert!(x + w <= two[1].span(CW).0, "{cols}: {two:?}");
        }
        for p in &parts {
            let may_be_cut = ["%b", "%s"].contains(&p.template.trim());
            assert!(may_be_cut || p.w == str_cells(&p.text), "half of {} at {cols}", p.template);
        }
        if let [.., last] = &parts[..] {
            let (x, w) = last.span(CW);
            assert!(parts.len() == 1 || x + w <= 8 + cols * CW, "{cols}: {last:?}");
        }
    }
    assert_eq!(templates(&laid(72)), "%m %b %+ %s %P %M %l:%c %p");
    // Permissions nobody reads first; then what was said, when there is not room for a
    // word or two of it; then the language.
    assert_eq!(templates(&laid(50)), "%m %b %+ %s %M %l:%c %p");
    assert_eq!(templates(&laid(46)), "%m %b %+ %M %l:%c %p");
    assert_eq!(templates(&laid(34)), "%m %b %+ %l:%c %p");
    // What is left is what the next key will do, and to what.
    assert_eq!(templates(&laid(20)), "%m %b %+");
    assert_eq!(templates(&laid(6)), "%b");
}

/// The block at each end stays while there is room for a word between them, and a long
/// name has more than that before anything else is let in. Of a path it is the end that
/// is read.
#[test]
fn a_long_name_gives_way_to_the_block_at_the_end_and_to_nothing_else() {
    let at = |cols: i32| {
        let (mut left, right) = shipped();
        left[1] = part("  %b", "  *leetcode problems*");
        let parts = lay_strip(left, right, 8, cols * CW, CW);
        (templates(&parts), parts[1].w)
    };
    assert_eq!(at(27), ("%m %b %+ %p".into(), 8));
    assert_eq!(at(33), ("%m %b %+ %p".into(), 14));
    assert_eq!(at(46), ("%m %b %+ %M %l:%c %p".into(), 15));
    let path = "/Users/someone/Code/harbour/";
    assert_eq!((cut_to(path, 9), cut_to(path, 40), cut_to("*leetcode*", 5)), ("…harbour/".into(), path.into(), "*lee…".into()));
}

/// A message is what gives way when it is long, and nothing beside it moves.
#[test]
fn a_long_message_is_cut_and_not_what_is_beside_it() {
    let at = |said: &str| {
        let (mut left, right) = shipped();
        left[3] = part("  %s", &format!("  {said}"));
        lay_strip(left, right, 8, 80 * CW, CW)
    };
    let (short, long) = (at("ok"), at(&"word ".repeat(40)));
    assert_eq!(templates(&short), templates(&long));
    for (a, b) in short.iter().zip(&long) {
        assert_eq!(a.x, b.x, "{} moved", a.template);
    }
    let (x, w) = long[3].span(CW);
    assert_eq!(x + w + CW, long[4].span(CW).0, "up to one cell from what is after it");
    assert_eq!(long[1].w, 7, "the name is whole");
}

/// A part is pressed anywhere on it, its own blanks and all, which for a block is what is
/// painted; and the empty middle of a strip is nothing.
#[test]
fn a_click_on_the_modeline_names_the_part_it_landed_on() {
    let parts = laid(100);
    let at = |cell: i32| part_at(&parts, 8 + cell * CW, CW).map(|p| p.template.trim());
    assert_eq!((at(0), at(7)), (Some("%m"), Some("%m")), "the block and not only its word");
    assert_eq!((at(8), at(16), at(17), at(18)), (Some("%b"), Some("%b"), Some("%+"), Some("%+")));
    assert_eq!(at(50), None);
    assert_eq!((at(99), at(100)), (Some("%p"), None));
    assert_eq!(part_at(&parts, 7, CW), None, "the margin");
}

/// An icon is two cells in front of the words it belongs to.
#[test]
fn a_fact_with_an_icon_has_room_for_it() {
    let icon = Some(std::sync::Arc::from("git.svg"));
    let p = Piece::new("%i  ", modeline::Segment { text: "main  ".into(), icon, ..Default::default() });
    assert_eq!((p.w, p.after, p.words(CW) - p.x), (6, 2, 2 * CW));
}

/// Whatever the style a strip is a line of text, its padding and the box round it, and
/// only a raised one has a box that nobody asked for.
#[test]
fn a_strip_is_as_tall_as_a_line_and_what_a_config_puts_round_it() {
    use ModelineStyle::*;
    for modeline in [Flat, Line, Bevel, Slant] {
        for (relief, pad) in [(0, 0), (0, 8), (3, 12), (-16, 64)] {
            let mut set = Settings { modeline_relief: relief, modeline_pad: pad, ..Settings::default() };
            set.look.modeline = modeline;
            let edge = if modeline == Bevel && relief == 0 { 3 } else { relief.abs() };
            let h = modeline_h(LH, 2.0, &set);
            assert_eq!(h, LH + pad + 2 * edge, "{modeline:?} {relief} {pad}");
            // A window with room for less than a strip has less of one, and no negative.
            for room in 0..h + 4 {
                let rect = modeline_rect(Area { x: 0, y: 0, w: 9, h: room }, h);
                assert!(rect.h == room.min(h) && rect.y + rect.h == room, "{rect:?}");
            }
        }
    }
}

/// A colour of the theme's is written on grounds the theme did not choose it for.
#[test]
fn a_colour_is_moved_until_it_can_be_read() {
    let (black, white, yellow) = ([0.0; 3], [1.0; 3], [1.0, 0.9, 0.3]);
    assert!((contrast(black, white) - 21.0).abs() < 0.1 && contrast(yellow, yellow) < 1.01);
    assert_eq!(legible(yellow, black, 4.5), yellow, "nothing wrong with it there");
    for ground in [white, [0.5; 3], [0.93, 0.9, 0.8], yellow] {
        let c = contrast(legible(yellow, ground, 4.5), ground);
        assert!((4.5..5.2).contains(&c), "and no further than it has to: {c} on {ground:?}");
    }
}

/// The two halves of a slope are the whole of its box between them, or a line of the
/// ground would show where two parts meet.
#[test]
fn the_drawn_shapes_cover_what_they_should() {
    let alpha = |s, w, h| shape_mask(s, w, h).chunks(4).map(|p| i32::from(p[3])).collect::<Vec<_>>();
    for (w, h) in [(9, 28), (18, 56), (7, 7)] {
        for (a, b) in alpha(Shape::SlopeEnd, w, h).iter().zip(alpha(Shape::SlopeStart, w, h)) {
            assert!((a + b - 255).abs() <= 1, "{a} and {b} in {w}x{h}");
        }
    }
}

/// A logo made small is the mean of what it was, without the clear margin round it.
#[test]
fn a_small_logo_has_no_margin_and_no_black_in_its_rim() {
    // A white square in a clear field, whose clear pixels are black as they are.
    let (side, from, to) = (100usize, 20, 80);
    let mut rgba = vec![0u8; side * side * 4];
    for y in from..to {
        for x in from..to {
            rgba[(y * side + x) * 4..][..4].fill(255);
        }
    }
    let image = Image { width: side as u32, height: side as u32, depth: 0, rgba };
    let (w, pixels) = shrunk(&image, 7).expect("there is something in it");
    assert_eq!((w, pixels.len()), (7, 7 * 7 * 4));
    assert!(pixels.iter().all(|&b| b == 255), "{pixels:?}");
    let clear = Image { width: 4, height: 4, depth: 0, rgba: vec![0; 64] };
    assert!(shrunk(&clear, 7).is_none());
}

/// The panel has the keys and what they do, so the strip under it has only what was
/// typed, and has that once whether or not a config gave it a part of its own.
#[test]
fn under_the_which_key_panel_the_strip_says_only_what_was_typed() {
    let said = |template: &'static str, text: &str| {
        (template, modeline::Segment { text: text.into(), ..Default::default() })
    };
    let list = "  SPC f-  f find-file   s save-file";
    let after = |mut left: Vec<_>, typed: &str| {
        let mut right = vec![said("%l:%c", "1:1")];
        only_what_was_typed(&mut left, &mut right, typed);
        assert_eq!(right.len(), 1);
        left.into_iter().map(|(_, s)| s.text).collect::<Vec<_>>()
    };
    let name = || said("  %b", "  main.rs");
    assert_eq!(after(vec![name(), said("  %k", "     [SPC f]"), said("  %s", list)], "SPC f"), ["  main.rs", "  SPC f-"]);
    assert_eq!(after(vec![name(), said("  %s", list)], "SPC f"), ["  main.rs", "  SPC f-"]);
    // A table somebody asked to read, with nothing typed.
    assert_eq!(after(vec![name(), said("  %s", list)], ""), ["  main.rs"]);
}

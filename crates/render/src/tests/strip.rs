//! The modeline's arithmetic: which parts are one thing, what a narrow window drops,
//! that a click names what is drawn under it, and that a strip has the room its style
//! draws in.

use super::*;
use zemacs_core::look::{Density, ModelineStyle};

const GAPS: Gaps = Gaps { word: 5, block: 14, pad: 0, chip: 7 };

/// A segment that says `text`, its blanks included, asked for by `template`.
fn seg(template: &'static str, text: &str, filled: bool) -> (&'static str, modeline::Segment) {
    (template, modeline::Segment { text: text.into(), filled, ..Default::default() })
}

/// Ten pixels to a character. A name may be cut to four of them, a message to six.
fn measure(p: &Piece) -> (i32, i32) {
    let w = p.text.chars().count() as i32 * 10;
    let least = if p.is('b') { 40 } else if p.is('s') { 60 } else { w };
    (w, w.min(least))
}

fn shipped() -> (Vec<Piece<'static>>, Vec<Piece<'static>>) {
    let left = [
        seg(" %m ", " NORMAL ", true),
        seg("  %b", "  main.rs", false),
        seg(" %+", " ●", false),
        seg("  %s", "  wrote 12 lines", false),
    ];
    let right = [
        seg("%B  ", "main  ", false),
        seg("%M  ", "Rust  ", false),
        seg("%l:%c  ", "12:40  ", false),
        seg("%p", "45%", false),
    ];
    (parts(&left, measure), parts(&right, measure))
}

fn texts<'p>(parts: &'p [Piece]) -> Vec<&'p str> {
    parts.iter().map(|p| p.template.trim()).collect()
}

/// Blanks are not drawn, they are how far apart two things are: one is a word's gap,
/// and more make it two things.
#[test]
fn a_blank_joins_two_parts_and_two_blanks_part_them() {
    let (left, right) = shipped();
    let (parts, blocks) = lay_strip(left, right, 2000, GAPS);
    assert!(parts.iter().all(|p| p.text == p.text.trim()));
    let of: Vec<_> = blocks.iter().map(|b| texts(&parts[b.parts.clone()])).collect();
    let want: &[&[&str]] = &[&["%m"], &["%b", "%+"], &["%s"], &["%B"], &["%M"], &["%l:%c"], &["%p"]];
    assert_eq!(of, want);
    // The name and its dot are a word apart, and the last part ends with the strip.
    assert_eq!(parts[2].x, parts[1].x + parts[1].w + GAPS.word);
    assert_eq!(parts.last().map(|p| p.x + p.w), Some(2000));
    // A template a config wrote with no blank between is one word.
    let run = [seg("%l:", "12:", false), seg("%c", "40", false)];
    let (parts, blocks) = lay_strip(parts_of(&run), Vec::new(), 500, GAPS);
    assert_eq!((parts[1].x, blocks.len()), (30, 1));
}

fn parts_of(side: &[(&'static str, modeline::Segment)]) -> Vec<Piece<'static>> {
    parts(side, measure)
}

/// As a window narrows its strip loses whole parts, the least useful first, and what
/// is left never runs into its neighbour or out of the window.
#[test]
fn a_narrow_strip_drops_the_least_useful_part_whole() {
    for room in 0..=700 {
        let (left, right) = shipped();
        let (parts, blocks) = lay_strip(left, right, room, GAPS);
        assert!(!parts.is_empty(), "a strip that says nothing at {room}");
        for b in blocks.windows(2) {
            assert!(b[0].x + b[0].w <= b[1].x, "{room}: {b:?}");
        }
        for p in &parts {
            let whole = p.is('b') || p.is('s') || p.w == p.text.chars().count() as i32 * 10;
            assert!(whole, "half of {} at {room}", p.template);
        }
        if parts.len() > 1 {
            let end = blocks.last().map_or(0, |b| b.x + b.w);
            assert!(end <= room, "{room}: {blocks:?}");
        }
    }
    let left_at = |room| {
        let (left, right) = shipped();
        texts(&lay_strip(left, right, room, GAPS).0).join(" ")
    };
    assert_eq!(left_at(620), "%m %b %+ %s %B %M %l:%c %p");
    // The branch before the language, though the room it was too long for still
    // holds a percentage; both before the message; and the message before the line.
    assert_eq!(left_at(380), "%m %b %+ %s %M %l:%c %p");
    assert_eq!(left_at(330), "%m %b %+ %s %l:%c %p");
    assert_eq!(left_at(230), "%m %b %+ %l:%c");
    // What is left is what the next key will do, and to what.
    assert_eq!(left_at(150), "%m %b %+");
    assert_eq!(left_at(30), "%b");
}

/// A message is what gives way when it is long, before a part it stands beside goes.
#[test]
fn a_long_message_is_cut_and_not_what_is_beside_it() {
    let left = [seg("  %b", "  main.rs", false), seg("  %s", &format!("  {}", "word ".repeat(40)), false)];
    let right = [seg("%l:%c", "12:40", false)];
    let (parts, _) = lay_strip(parts_of(&left), parts_of(&right), 400, GAPS);
    assert_eq!(texts(&parts), ["%b", "%s", "%l:%c"]);
    assert_eq!(parts[0].w, 70, "the name is whole");
    assert!(parts[1].w >= 200 && parts[1].x + parts[1].w + GAPS.block <= parts[2].x, "{parts:?}");
}

/// A message goes between the two groups and moves neither, however long it is. Where
/// there is no room for even a little of it, it has the right group's until it is read;
/// the mode and the name are never what gives way.
#[test]
fn a_message_goes_between_the_groups_and_moves_neither() {
    let (left, right) = shipped();
    let quiet: Vec<_> = left.into_iter().filter(|p| !p.is('s')).collect();
    let at = |room: i32, text: &str| {
        let (mut parts, mut blocks) = lay_strip(quiet.clone(), right.clone(), room, GAPS);
        let before = parts.clone();
        let said = parts_of(&[seg("  %s", &format!("  {text}"), false)]).remove(0);
        say(&mut parts, &mut blocks, said, room, 60, GAPS);
        (before, parts, blocks)
    };
    for text in ["ok", "wrote 12 lines", &"word ".repeat(60)] {
        for room in 0..=900 {
            let (before, parts, blocks) = at(room, text);
            let rest: Vec<_> = parts.iter().filter(|p| !p.is('s')).cloned().collect();
            let left = before.iter().filter(|p| p.is('m') || p.is('b') || p.is('+')).count();
            assert!(rest == before || rest == before[..left], "{room}: {rest:?}");
            assert_eq!(blocks.iter().map(|b| b.parts.len()).sum::<usize>(), parts.len());
            for b in blocks.windows(2) {
                assert!(b[0].x + b[0].w <= b[1].x && b[0].parts.end == b[1].parts.start, "{room}: {b:?}");
            }
            if let Some(i) = parts.iter().position(|p| p.is('s')) {
                assert!(parts[i].w >= parts[i].full.min(60) && parts[i].x + parts[i].w <= room, "{room}");
                // A click on it is a click on the message.
                let hit = part_at(&parts, &blocks, parts[i].x + 1).map(|p| p.template);
                assert_eq!(hit, Some("  %s"));
            }
        }
    }
    assert!(at(900, "ok").1.iter().any(|p| p.is('p')), "a wide window has both");
    let narrow = at(330, "wrote 12 lines").1;
    assert!(narrow.iter().any(|p| p.is('s')) && !narrow.iter().any(|p| p.is('l')), "{narrow:?}");
}

/// The boundary between two parts, the end of a chip past its words, and the empty
/// middle of a strip: what a click says it hit is what was drawn there.
#[test]
fn a_click_on_the_modeline_names_the_part_it_landed_on() {
    let (left, right) = shipped();
    let (parts, blocks) = lay_strip(left, right, 900, GAPS);
    let at = |x| part_at(&parts, &blocks, x).map(|p| p.template.trim());
    assert_eq!((at(0), at(73)), (Some("%m"), Some("%m")), "the chip and not only its word");
    assert_eq!(at(74), None, "the gap after it is nobody's");
    let (name, dot) = (&parts[1], &parts[2]);
    assert_eq!((at(name.x), at(name.x + name.w - 1)), (Some("%b"), Some("%b")));
    assert_eq!((at(dot.x - 1), at(dot.x)), (Some("%+"), Some("%+")), "halfway to its neighbour");
    assert_eq!(at(450), None);
    assert_eq!((at(899), at(900), at(-1)), (Some("%p"), None, None));
}

/// Whatever the look, the strip a pane keeps is tall enough for its words with the
/// config's padding whole, and the bar is inside it.
#[test]
fn every_style_keeps_the_room_it_draws_in() {
    use ModelineStyle::*;
    for modeline in [Flat, Line, Bevel, Pills, Island, Slant, Bare] {
        for (relief, pad, border) in [(0, 0, 1), (3, 12, 0), (-16, 64, 3)] {
            for density in [Density::Compact, Density::Normal, Density::Roomy] {
                let mut set = Settings { modeline_relief: relief, modeline_pad: pad, ..Settings::default() };
                (set.look.modeline, set.look.border, set.look.density) = (modeline, border, density);
                let h = modeline_h(LH, 2.0, &set);
                let rect = modeline_rect(Area { x: 40, y: 0, w: 900, h: 700 }, h);
                let bar = bar_in(rect, strip_room(&set, 2.0));
                let edges = 2 * relief.abs();
                assert!(bar.h >= LH + pad + edges, "{modeline:?} {bar:?} {pad} {relief}");
                assert!(bar.x >= rect.x && bar.x + bar.w <= rect.x + rect.w, "{modeline:?} {bar:?}");
                assert!(bar.y >= rect.y && bar.y + bar.h <= rect.y + rect.h, "{modeline:?} {bar:?}");
                // Clear of the window's edges, for the two that float.
                assert_eq!(bar.y + bar.h < rect.y + rect.h, matches!(modeline, Pills | Island));
            }
        }
        // A window with room for less than a strip has less of one, and no negative.
        let mut set = Settings::default();
        set.look.modeline = modeline;
        for h in 0..40 {
            let rect = modeline_rect(Area { x: 0, y: 0, w: 9, h }, modeline_h(LH, 2.0, &set));
            let bar = bar_in(rect, strip_room(&set, 2.0));
            assert!(bar.w >= 0 && bar.h >= 0 && bar.y + bar.h <= h, "{modeline:?} {h} {bar:?}");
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
        assert!(contrast(legible(yellow, ground, 4.5), ground) >= 4.5, "{ground:?}");
    }
}

/// The two halves of a slope are the whole of its box between them, or a line of the
/// ground would show where two parts meet; and the signs are not empty.
#[test]
fn the_drawn_shapes_cover_what_they_should() {
    let alpha = |s, w, h| shape_mask(s, w, h).chunks(4).map(|p| i32::from(p[3])).collect::<Vec<_>>();
    for (w, h) in [(9, 28), (18, 56), (7, 7)] {
        for (a, b) in alpha(Shape::SlopeEnd, w, h).iter().zip(alpha(Shape::SlopeStart, w, h)) {
            assert!((a + b - 255).abs() <= 1, "{a} and {b} in {w}x{h}");
        }
    }
    for sign in [Shape::Padlock, Shape::Branch] {
        for side in [9, 14, 30] {
            let mask = alpha(sign, side, side);
            let ink = mask.iter().sum::<i32>() / 255;
            assert!(ink > side && ink < side * side * 2 / 3, "{sign:?} at {side}: {ink}");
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
    assert_eq!(after(vec![name(), said("  %k", "     [SPC f]"), said("  %s", list)], "SPC f"), ["  main.rs", "     [SPC f]"]);
    assert_eq!(after(vec![name(), said("  %s", list)], "SPC f"), ["  main.rs", "  SPC f"]);
    // A table somebody asked to read, with nothing typed.
    assert_eq!(after(vec![name(), said("  %s", list)], ""), ["  main.rs"]);
}

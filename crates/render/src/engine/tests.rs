//! Shapes written down and drawn by the processor, without a window. That the
//! graphics card draws the same is `crates/app/tests/gpu.rs`, which needs one.

use super::soft::{self, Pixels};
use super::*;
use zemacs_paint::{Affine, Ink, Paint, Print, Spread, Stop};

/// `stamps` over a picture all of one colour.
fn drawn(stamps: &[Stamp], (w, h): (usize, usize), ground: [u8; 4]) -> Pixels {
    let mut to = Pixels { w, h, px: vec![ground; w * h] };
    let mut list = List::default();
    for s in stamps {
        let (patch, _) = list.patch(s).expect("a shape");
        soft::fill(&mut to, (0, 0), (0, 0), &patch, &list.numbers, None);
    }
    to
}

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const NOTHING: [u8; 4] = [0; 4];

fn red(form: Form<'_>) -> Stamp<'_> {
    Stamp { form, fill: Fill::Ink(RED), out: Affine::ID, alpha: 1.0 }
}

/// How solid the pixel is, on a picture that began as nothing.
fn alpha(p: &Pixels, x: usize, y: usize) -> u8 {
    p.px[y * p.w + x][3]
}

#[test]
fn a_box_is_round_on_the_outside_of_every_corner_and_sharp_along_its_sides() {
    let p = drawn(&[red(Form::full([2.0, 2.0, 30.0, 20.0], [6.0; 4]))], (34, 24), NOTHING);
    for (x, y) in [(2, 2), (31, 2), (2, 21), (31, 21), (1, 12), (17, 1)] {
        assert_eq!(alpha(&p, x, y), 0, "({x}, {y})");
    }
    for (x, y) in [(2, 12), (31, 12), (17, 2), (17, 21), (17, 12), (8, 8)] {
        assert_eq!(p.px[y * p.w + x], [0, 0, 255, 255], "({x}, {y})");
    }
    for y in 0..24 {
        for x in 0..34 {
            assert_eq!(alpha(&p, x, y), alpha(&p, 33 - x, y));
            assert_eq!(alpha(&p, x, y), alpha(&p, x, 23 - y));
        }
    }
    assert!((2..9).any(|i| (1..255).contains(&alpha(&p, i, i))), "a staircase");
}

#[test]
fn each_corner_is_its_own_and_none_is_more_than_half_the_box() {
    let p = drawn(&[red(Form::full([0.0, 0.0, 20.0, 20.0], [8.0, 0.0, 0.0, 0.0]))], (20, 20), NOTHING);
    assert_eq!((alpha(&p, 0, 0), alpha(&p, 19, 0), alpha(&p, 0, 19), alpha(&p, 19, 19)), (0, 255, 255, 255));
    let p = drawn(&[red(Form::full([0.0, 0.0, 30.0, 6.0], [99.0; 4]))], (30, 6), NOTHING);
    assert!(alpha(&p, 0, 0) < 40 && alpha(&p, 15, 0) == 255 && alpha(&p, 0, 3) > 200, "a strip with round ends");
}

#[test]
fn a_border_is_as_wide_as_it_says_inside_the_box() {
    let p = drawn(&[red(Form::Box { at: [0.0, 0.0, 20.0, 20.0], radii: [0.0; 4], band: (-3.0, 0.0) })], (20, 20), NOTHING);
    let row: Vec<u8> = (0..20).map(|x| alpha(&p, x, 10)).collect();
    assert_eq!(row.iter().filter(|a| **a == 255).count(), 6);
    assert_eq!((row[2], row[3], row[16], row[17]), (255, 0, 0, 255));
}

#[test]
fn a_shadow_is_half_there_at_the_edge_fades_both_ways_and_stays_out_from_under_its_box() {
    let at = [20.0, 20.0, 60.0, 40.0];
    let free = drawn(&[red(Form::Shadow { over: None, at, radii: [0.0; 4], blur: 5.0 })], (100, 80), NOTHING);
    let edge = i32::from(alpha(&free, 20, 40));
    assert!((edge - 134).abs() < 8, "{edge}: a tenth of a blur inside the middle of it");
    assert!(alpha(&free, 50, 40) > 252 && alpha(&free, 3, 40) < 2);
    assert!((5..20).all(|x| alpha(&free, x, 40) <= alpha(&free, x + 1, 40)));
    let cut = drawn(&[red(Form::Shadow { over: Some((at, [0.0; 4])), at, radii: [0.0; 4], blur: 5.0 })], (100, 80), NOTHING);
    assert_eq!(alpha(&cut, 21, 40), 0, "glass does not show the shadow it casts");
    assert_eq!(alpha(&cut, 15, 40), alpha(&free, 15, 40));
}

#[test]
fn a_gradient_goes_the_way_css_says() {
    let stop = |at: f32, c: [f32; 4]| Stop { at: at.into(), ink: Ink::rgba(c) };
    let stops = vec![stop(0.0, [0.0, 0.0, 0.0, 1.0]), stop(1.0, [1.0, 1.0, 1.0, 1.0])];
    let fill = |paint: &Paint| {
        let at = [0.0, 0.0, 40.0, 20.0];
        let p = drawn(&[Stamp { form: Form::full(at, [0.0; 4]), fill: Fill::Paint(paint, at), out: Affine::ID, alpha: 1.0 }], (40, 20), NOTHING);
        move |x: usize, y: usize| i32::from(p.px[y * 40 + x][0])
    };
    let right = fill(&Paint::Linear { angle: 90.into(), line: None, stops: stops.clone(), spread: Spread::Pad, print: Print::Smooth });
    assert!(right(0, 10) < 6 && right(39, 10) > 249 && (right(20, 10) - 131).abs() < 4);
    assert!((right(20, 0) - right(20, 19)).abs() < 3);
    let up = fill(&Paint::Linear { angle: 0.into(), line: None, stops: stops.clone(), spread: Spread::Pad, print: Print::Smooth });
    assert!(up(5, 19) < 12 && up(5, 0) > 243);
    let out = fill(&Paint::Radial { at: [0.5.into(), 0.5.into()], radius: 1.into(), fit: false, stops: stops.clone(), spread: Spread::Pad, print: Print::Smooth });
    assert!(out(20, 10) < 12 && out(0, 0) > 240 && (out(10, 10) - out(20, 0)).abs() < 8, "as round as a circle in a box that is not square");
    let round = fill(&Paint::Conic { at: [0.5.into(), 0.5.into()], from: 0.into(), stops, spread: Spread::Pad, print: Print::Smooth });
    assert!(round(20, 0) < 12 && (round(39, 10) - 64).abs() < 6 && (round(0, 10) - 191).abs() < 6);
}

#[test]
fn a_box_turned_a_quarter_is_the_same_as_one_that_was_never_turned() {
    let lying = red(Form::full([10.0, 15.0, 20.0, 10.0], [3.0; 4]));
    let turn = Affine::shift(20.0, 20.0).then_inside(Affine::turn(90.0)).then_inside(Affine::shift(-20.0, -20.0));
    let standing = red(Form::full([15.0, 10.0, 10.0, 20.0], [3.0; 4]));
    let a = drawn(&[Stamp { out: turn, ..lying }], (40, 40), NOTHING);
    let b = drawn(&[standing], (40, 40), NOTHING);
    let off = a.px.iter().zip(&b.px).map(|(a, b)| a[3].abs_diff(b[3])).max();
    assert!(off <= Some(1), "{off:?}");
}

/// A dithered gradient has the colours it was given and no others, more and more of the
/// second along it, in squares that are all the same size.
#[test]
fn a_dithered_gradient_has_two_colours_and_nothing_between() {
    let stop = |at: f32, v: f32| Stop { at: at.into(), ink: Ink::rgba([v, v, v, 1.0]) };
    let paint = Paint::Linear { angle: 90.into(), line: None, stops: vec![stop(0.0, 0.0), stop(1.0, 1.0)], spread: Spread::Pad, print: Print::Dither(2.0.into()) };
    let at = [0.0, 0.0, 64.0, 16.0];
    let p = drawn(&[Stamp { form: Form::full(at, [0.0; 4]), fill: Fill::Paint(&paint, at), out: Affine::ID, alpha: 1.0 }], (64, 16), NOTHING);
    assert!(p.px.iter().all(|c| c[0] == 0 || c[0] == 255));
    let lit = |from: usize| (0..16 * 16).filter(|i| p.px[i / 16 * 64 + from + i % 16][0] == 255).count();
    let quarters: Vec<usize> = (0..4).map(|q| lit(q * 16)).collect();
    assert!(quarters.windows(2).all(|w| w[0] < w[1]), "{quarters:?}");
    for (x, y) in (0..16).step_by(2).flat_map(|y| (0..64).step_by(2).map(move |x| (x, y))) {
        let c = p.px[y * 64 + x];
        assert!([(1, 0), (0, 1), (1, 1)].iter().all(|(dx, dy)| p.px[(y + dy) * 64 + x + dx] == c), "half a square at {x}, {y}");
    }
}

/// Behind the glass: what is lit lights what is beside it and not the far side of the
/// page, the rows are as many as they should be, and a dial at 0 does nothing.
#[test]
fn a_tube_does_what_its_dials_say_and_nothing_else() {
    const W: usize = 120;
    let page = [20u8, 16, 12, 255];
    let mut before = Pixels { w: W, h: 90, px: vec![page; W * 90] };
    (0..90 * 10).for_each(|i| before.px[i / 10 * W + i % 10] = [255; 4]);
    let seen = |dials: Tube| {
        let mut p = Pixels { w: W, h: 90, px: before.px.clone() };
        let ground = [page[2], page[1], page[0]].map(|v| f32::from(v) / 255.0);
        let t = Tube { page: ground, density: 1.0, ..dials };
        soft::screen(&mut p, &t.rows((W as u32, 90)), if t.glow > 0.0 { t.spill() } else { 0.0 });
        p
    };
    let off = seen(Tube::default());
    assert!(off.px.iter().zip(&before.px).all(|(a, b)| (0..3).all(|i| a[i].abs_diff(b[i]) <= 1)));
    let glow = seen(Tube { glow: 1.0, ..Tube::default() });
    let at = |p: &Pixels, x: usize, y: usize| i32::from(p.px[y * W + x][1]);
    assert!(at(&glow, 11, 45) > 60 && at(&glow, 14, 45) > at(&glow, 18, 45), "{} {}", at(&glow, 11, 45), at(&glow, 14, 45));
    assert!((at(&glow, 100, 45) - 16).abs() <= 1, "the page does not glow");
    // A letter cut out of a bright block, 4 pixels wide, is still to be read there: 4.5
    // to 1, which is what everything written on a block is held to.
    let mut block = Pixels { w: W, h: 90, px: vec![[90, 220, 250, 255]; W * 90] };
    (0..90).for_each(|y| (60..64).for_each(|x| block.px[y * W + x] = page));
    let t = Tube { glow: 0.6, page: [page[2], page[1], page[0]].map(|v| f32::from(v) / 255.0), density: 1.0, ..Tube::default() };
    soft::screen(&mut block, &t.rows((W as u32, 90)), t.spill());
    assert!((at(&block, 20, 45) - 220).abs() <= 1, "a bar all of one colour stays that colour: {}", at(&block, 20, 45));
    let seen_at = |x: usize| [2, 1, 0].map(|i| f32::from(block.px[45 * W + x][i]) / 255.0);
    let told = crate::contrast(seen_at(20), seen_at(62));
    assert!(told > 4.5, "the letter filled up: {told}");
    let rows = seen(Tube { scanlines: 1.0, ..Tube::default() });
    let dark = (1..89).filter(|&y| at(&rows, 5, y) < at(&rows, 5, y - 1) && at(&rows, 5, y) <= at(&rows, 5, y + 1)).count();
    assert!((28..=31).contains(&dark), "{dark} rows of three pixels");
    let curved = seen(Tube { curve: 1.0, ..Tube::default() });
    assert!(at(&curved, 0, 0) == 0 && at(&curved, 0, 45) > 200, "nothing past the corner, and the side where it was");
}

/// What is past the most layers a frame has is drawn as it would be on none. A mask has
/// to go with the layer it is a mask of: on what is under that it would be a hole.
#[test]
fn a_layer_taken_out_leaves_what_is_on_it_and_takes_its_masks_along() {
    let area = Rect::new(0, 0, 9, 9);
    let shapes = |n: usize| Op::Shapes { tex: std::ptr::null_mut(), clip: None, span: n..n + 1 };
    let pop = |mask| Op::Pop(super::shape::Back { mask, ..Default::default() }, None);
    let push = || Op::Push { area };
    // Under it; the layer; a thing; its mask, which has a layer of its own; a layer on it.
    let ops = vec![shapes(0), push(), shapes(1), push(), shapes(2), push(), shapes(3), pop(false), pop(true), push(), shapes(4), pop(false)];
    let mut list = List { ops, ..Default::default() };
    list.flatten(1, &[3]);
    let said: Vec<String> = list.ops.iter().map(|op| match op {
        Op::Shapes { span, .. } => span.start.to_string(),
        Op::Push { .. } => "(".into(),
        Op::Pop(..) => ")".into(),
        _ => "?".into(),
    }).collect();
    assert_eq!(said.concat(), "01(4)");
}

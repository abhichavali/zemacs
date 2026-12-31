//! The slide with no window open: where a pane is drawn, frame by frame, after
//! its view moved.

use super::*;
use crate::slide::{Slide, View};
use std::time::{Duration, Instant};
use zemacs_core::rows::{rows_back, rows_between, rows_fwd};

const H: i32 = 20;
const LAST: usize = 100_000;

/// A forty-row pane starting at `line`, and a clock that only goes forward by
/// the frames it is given.
struct Pane1 {
    slide: Slide,
    view: View,
    now: Instant,
    ms: u32,
}

impl Pane1 {
    fn at(line: usize) -> Self {
        let pane = Pane { rows: 40, text_w: 800, cell_w: 10, line_h: H, ascent: 15, ..Default::default() };
        let view = View { buffer: 1, pane, row_h: H, top: (line, 0), px: (0, 0, 0) };
        let now = Instant::now();
        Pane1 { slide: Slide::new(view, now), view, now, ms: 100 }
    }

    /// One frame, `ms` after the last, with every line one row tall. Answers
    /// how far down the file it was drawn, in pixels.
    fn frame(&mut self, ms: u64) -> i32 {
        self.now += Duration::from_millis(ms);
        self.slide.step(self.view, self.ms, self.now, LAST, |_| 1);
        self.view.top.0 as i32 * H + sub_row_px(self.view.top.0, self.view.top.1, self.view.px)
            - self.slide.px()
    }

    fn go(&mut self, line: usize) {
        self.view.top = (line, 0);
    }
}

#[test]
fn a_view_a_key_moved_slides_there_without_turning_back_and_then_rests() {
    let mut p = Pane1::at(100);
    p.frame(5000); // idle: the time before the key is not the slide's
    p.go(120);
    let mut drawn = vec![p.frame(5000)];
    assert!(drawn[0] > 2000, "the key's own frame already moves: {drawn:?}");
    assert!(drawn[0] < 2200, "but not most of the way: {drawn:?}");
    while p.slide.px() != 0 {
        drawn.push(p.frame(8));
        assert!(drawn.len() < 20, "over in about the 100 ms asked for: {drawn:?}");
    }
    assert!(drawn.windows(2).all(|w| w[0] <= w[1]), "{drawn:?}");
    assert!(drawn.len() > 8, "it was seen moving: {drawn:?}");
    assert_eq!(p.frame(8), 2400, "and it ends exactly on the view");
}

#[test]
fn a_held_key_is_one_motion_and_not_a_step_per_press() {
    let mut p = Pane1::at(100);
    let mut drawn = vec![p.frame(8)];
    // A line every 32 ms, as key repeat has it, at 120 frames a second.
    for press in 1..=30 {
        p.go(100 + press);
        drawn.extend((0..4).map(|_| p.frame(8)));
    }
    let steps: Vec<i32> = drawn.windows(2).map(|w| w[1] - w[0]).skip(20).collect();
    // Twenty pixels every four frames is five a frame. A curve that started
    // again on each press would stop between two of them, or leap.
    assert!(steps.iter().all(|s| (2..=9).contains(s)), "{steps:?}");
    assert!(p.slide.px() < H, "never more than a row behind: {}", p.slide.px());
}

#[test]
fn turning_back_mid_slide_does_not_overshoot() {
    let mut p = Pane1::at(100);
    p.go(120);
    p.frame(8);
    p.frame(8);
    p.go(119); // the target jumps to just ahead of a view moving fast
    p.frame(30);
    p.go(118);
    for _ in 0..30 {
        assert!(p.frame(8) <= 120 * H, "past everything it was ever asked for");
    }
    assert_eq!(p.slide.px(), 0);
}

#[test]
fn views_with_nothing_in_common_are_not_slid_between() {
    let moved = |change: fn(&mut Pane1)| {
        let mut p = Pane1::at(100);
        p.go(120);
        p.frame(8);
        assert_ne!(p.slide.px(), 0);
        change(&mut p);
        p.frame(8);
        p.slide.px()
    };
    assert_ne!(moved(|p| p.go(160)), 0, "a screenful is still a slide");
    assert_eq!(moved(|p| p.go(161)), 0, "a row past it is not");
    assert_eq!(moved(|p| p.go(99_000)), 0);
    assert_eq!(moved(|p| p.view.buffer = 2), 0);
    assert_eq!(moved(|p| p.view.pane.text_w = 400), 0, "the pane was resized");
    assert_eq!(moved(|p| p.view.pane.line_h = 30), 0, "zoomed, or another font");
    assert_eq!(moved(|p| p.ms = 0), 0, "turned off");
}

#[test]
fn the_wheel_moves_the_drawn_view_by_exactly_what_it_moved_the_real_one() {
    let mut p = Pane1::at(100);
    p.frame(8);
    // What `Editor::scroll_pixels` leaves: a row, and the pixels into it.
    (p.view.top, p.view.px) = ((102, 0), (102, 0, 7));
    assert_eq!(p.frame(8), 102 * H + 7, "drawn where it is, not on the way");

    // The first row of a file matches the zeroes the triple starts with, and
    // is still a key's move when nothing stamped it.
    let mut p = Pane1::at(3);
    p.frame(8);
    p.go(0);
    assert!(p.frame(8) > 0, "g g near the top slides");

    // A key after the wheel starts from where the wheel left the picture.
    let mut p = Pane1::at(100);
    p.frame(8);
    (p.view.top, p.view.px) = ((102, 0), (102, 0, 7));
    p.frame(8);
    p.go(103);
    let drawn = p.frame(8);
    assert!((102 * H + 7..103 * H).contains(&drawn), "{drawn}");
}

#[test]
fn a_slide_is_drawn_from_the_text_as_it_is_now() {
    // Folds, wrapped lines and tall ones: rows are not lines.
    let rows = |l: usize| [1usize, 0, 3, 2][l % 4];
    assert_eq!(rows_between(rows, 99, (0, 0), (4, 0), 40), Some(6));
    assert_eq!(rows_between(rows, 99, (4, 0), (2, 1), 40), Some(-4));
    assert_eq!(rows_between(rows, 99, (0, 0), (99, 0), 40), None);
    assert_eq!(rows_fwd(rows, 99, (0, 0), 6), (4, 0));
    assert_eq!(rows_back(rows, (4, 0), 4), (2, 1));

    // The last ninety thousand lines are deleted with the view among them: no
    // line that is gone is asked about.
    let mut p = Pane1::at(99_020);
    p.frame(8);
    p.go(9_990);
    let asked = |l: usize| {
        assert!(l <= 10_000, "line {l} is not there any more");
        1
    };
    p.slide.step(p.view, 100, p.now, 10_000, asked);

    let ed = Editor::new();
    let win = ed.frames[0].current_window();
    let drawn = p.slide.window(win).expect("ten rows is a slide");
    assert!((9_991..=10_000).contains(&drawn.view.scroll), "{}", drawn.view.scroll);
    assert_eq!((drawn.view.scroll, drawn.view.scroll_row), (drawn.view.scroll_px.0, drawn.view.scroll_px.1));

    // Most of the text above goes while the view slides down into it: what is
    // left is drawn from its first row, not from a row that is not there.
    let mut p = Pane1::at(0);
    p.go(30);
    p.frame(8);
    p.go(2);
    let mut frame = || {
        p.now += Duration::from_millis(8);
        p.slide.step(p.view, 100, p.now, 2, |_| 1);
        p.slide.px()
    };
    let mut left = vec![frame()];
    assert_eq!(left[0], 2 * H, "the two rows there are, and no more");
    while left.last() != Some(&0) {
        left.push(frame());
    }
    assert!(left.windows(2).all(|w| w[0] > w[1]), "{left:?}");
}

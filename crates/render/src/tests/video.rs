//! Where in a pane a film's picture goes.

use super::*;
use crate::video::fit;

fn fitted(w: i32, h: i32, size: (u32, u32)) -> [i32; 4] {
    let a = fit(Area { x: 10, y: 20, w, h }, size);
    [a.x, a.y, a.w, a.h]
}

#[test]
fn a_picture_is_as_large_as_the_pane_holds_and_keeps_its_shape() {
    // Bars above and below, bars at the sides, and none.
    assert_eq!(fitted(1600, 1000, (320, 180)), [10, 70, 1600, 900]);
    assert_eq!(fitted(1000, 500, (90, 160)), [10 + 359, 20, 281, 500]);
    assert_eq!(fitted(640, 360, (1920, 1080)), [10, 20, 640, 360]);
    // A pane squeezed to nothing, and a film that has not said its size.
    assert_eq!(fitted(0, 500, (320, 180))[2..], [0, 0]);
    assert_eq!(fitted(100, -3, (0, 0))[2..], [0, 0]);
}

//! The glass in front of the picture: what an old terminal's tube does to everything
//! that is on it, done to the finished frame.
//!
//! Four things, each as much as it is asked for and none of them there at 0: the dark
//! between the rows the beam draws, the light a lit row spills on the glass round it,
//! the curve of the glass, and the corners it reaches less of. `screen` in
//! `shapes.metal` and [`super::soft::screen`] are the same arithmetic.

/// How much of each, from 0 to 1, and what it has to know of the page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Tube {
    pub scanlines: f32,
    pub glow: f32,
    pub curve: f32,
    pub vignette: f32,
    /// What does not glow: the colour that most of the picture is.
    pub page: [f32; 3],
    /// Pixels to a point.
    pub density: f32,
}

/// How much farther from the middle the corners are behind the glass than on it, of
/// half the picture, at most.
const BULGE: f32 = 0.05;

impl Tube {
    pub(crate) fn is_on(&self) -> bool {
        [self.scanlines, self.glow, self.curve, self.vignette].iter().any(|v| *v > 0.0)
    }

    /// The width of the curve its light falls off by, in pixels.
    pub(super) fn spill(&self) -> f32 {
        3.5 * self.density
    }

    pub(super) fn rows(&self, (w, h): (u32, u32)) -> [[f32; 4]; 3] {
        // On whole pixels, or some rows would be thicker than others, and never every
        // other one, which is a grey.
        let period = (self.density * 2.0).round().max(3.0);
        [
            [self.scanlines, self.glow, self.curve * BULGE, self.vignette],
            [w as f32, h as f32, period, 0.0],
            [self.page[0], self.page[1], self.page[2], 0.0],
        ]
    }

    /// The pixel of the picture that is seen at a pixel of the screen: the one under
    /// the pointer, where the glass is curved.
    pub(crate) fn behind(&self, (x, y): (i32, i32), size: (u32, u32)) -> (i32, i32) {
        if self.curve <= 0.0 {
            return (x, y);
        }
        let [u, v] = bent([x as f32 + 0.5, y as f32 + 0.5], [size.0 as f32, size.1 as f32], self.curve * BULGE);
        (u.floor() as i32, v.floor() as i32)
    }
}

/// Where a point of a picture `size` large that bulges by `k` is on the flat one.
pub(super) fn bent(p: [f32; 2], size: [f32; 2], k: f32) -> [f32; 2] {
    let c = [p[0] / size[0] * 2.0 - 1.0, p[1] / size[1] * 2.0 - 1.0];
    let out = |i: usize| (c[i] * (1.0 + k * c[1 - i] * c[1 - i]) * 0.5 + 0.5) * size[i];
    [out(0), out(1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click lands on what is seen there, so it has to be the same curve, and a
    /// flat glass must not move it at all.
    #[test]
    fn a_curved_glass_moves_the_corners_and_neither_the_middle_nor_the_sides() {
        let size = (2000, 1000);
        let flat = Tube { scanlines: 1.0, ..Tube::default() };
        assert_eq!(flat.behind((3, 7), size), (3, 7));
        let t = Tube { curve: 1.0, ..Tube::default() };
        assert_eq!(t.behind((1000, 500), size), (1000, 500));
        assert_eq!(t.behind((0, 500), size).0, 0);
        let (x, y) = t.behind((100, 50), size);
        assert!((50..100).contains(&x) && (25..50).contains(&y), "{x} {y}");
        assert!(t.behind((0, 0), size).0 < 0, "past the corner there is nothing");
    }
}

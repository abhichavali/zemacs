//! A box whose corners are not all alike, for a selection that steps in and out from
//! line to line; and drawing inside another shape's edges.
//!
//! [`Renderer::fill_rounded`] is for a panel, whose four corners are one quarter of
//! a disc each. The quarters themselves are [`Stamp`]s.

use super::*;

impl Renderer {
    /// A box with a radius for each corner: top left, top right, bottom left,
    /// bottom right. No pixel is painted twice, so it may be translucent.
    pub(crate) fn fill_corners(&mut self, a: Area, radii: [i32; 4], color: Color) {
        if a.w <= 0 || a.h <= 0 {
            return;
        }
        let most = (a.w / 2).min(a.h / 2);
        let [tl, tr, bl, br] = radii.map(|r| r.clamp(0, most));
        let (left, right) = (tl.max(bl), tr.max(br));
        self.fill(a.x + left, a.y, a.w - left - right, a.h, color);
        let (x1, y1) = (a.x + a.w, a.y + a.h);
        // Each side is a strip as wide as its bigger corner, less the two corners,
        // with the step beside the smaller one filled in.
        for (h, x, w, top, bottom) in [(0, a.x, left, tl, bl), (1, x1 - right, right, tr, br)] {
            self.fill(x, a.y + top, w, a.h - top - bottom, color);
            for (v, r, y) in [(0, top, a.y), (1, bottom, y1 - bottom)] {
                let (corner, rest) = if h == 0 { (x, x + r) } else { (x + w - r, x) };
                self.stamp(Stamp::Inside(r), Some((h, v)), corner, y, color);
                self.fill(rest, y, w - r, r, color);
            }
        }
    }

    /// Do `draw` with nothing outside `a` touched, and the clip put back after.
    pub(crate) fn within(&mut self, a: Area, draw: impl FnOnce(&mut Self)) {
        use sdl3::render::ClippingRect;
        let was = match self.canvas.clip_rect() {
            ClippingRect::Some(r) => Some(Area { x: r.x(), y: r.y(), w: r.width() as i32, h: r.height() as i32 }),
            ClippingRect::Zero => return,
            ClippingRect::None => None,
        };
        let a = was.map_or(a, |was| overlap(a, was));
        if a.w <= 0 || a.h <= 0 {
            return;
        }
        self.set_clip(a);
        draw(self);
        match was {
            Some(was) => self.set_clip(was),
            None => self.clear_clip(),
        }
    }
}

/// What two rectangles share, empty when that is nothing.
pub(crate) fn overlap(a: Area, b: Area) -> Area {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    Area { x, y, w: (x1 - x).max(0), h: (y1 - y).max(0) }
}

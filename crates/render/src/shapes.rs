//! A box whose corners are not all alike, for a selection that steps in and out from
//! line to line; and drawing inside another shape's edges.
//!
//! [`Renderer::fill_rounded`] is for a panel, whose four corners are alike.

use super::*;
use engine::{Fill, Form, Stamp};
use zemacs_paint::Affine;

impl Renderer {
    /// A box with a radius for each corner: top left, top right, bottom left,
    /// bottom right.
    pub(crate) fn fill_corners(&mut self, a: Area, radii: [i32; 4], color: Color) {
        if a.w <= 0 || a.h <= 0 {
            return;
        }
        let color = self.tint(color);
        if color.a == 0 {
            return;
        }
        let most = (a.w / 2).min(a.h / 2);
        let [tl, tr, bl, br] = radii.map(|r| r.clamp(0, most) as f32);
        let form = Form::full([a.x as f32, a.y as f32, a.w as f32, a.h as f32], [tl, tr, br, bl]);
        self.canvas.stamp(&Stamp { form, fill: Fill::Ink(ink(color)), out: Affine::ID, alpha: 1.0 });
        self.draws += 1;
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

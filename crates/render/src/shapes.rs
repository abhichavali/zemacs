//! Boxes whose corners are not all alike: a selection that steps in and out from
//! line to line, and a rounded line round something with nothing inside it.
//!
//! [`Renderer::fill_rounded`] is for a panel, whose four corners are one
//! quarter of a disc each. These are the two shapes it cannot make: a corner of
//! any radius at each end, with the piece that fills the *inside* of a bend, and
//! a ring.

use super::*;

/// A quarter of what, `r` pixels across. The whole of it is a texture `2r`
/// square, white with the shape in its alpha as a corner's mask is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Piece {
    Disc(i32),
    /// All but the disc: what fills the bend where two boxes meet.
    Notch(i32),
    /// The line round a disc, and how wide it is.
    Ring(i32, i32),
}

/// Which quarter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quarter {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

use Quarter::*;

impl Renderer {
    /// Draw a quarter of a piece with its top left corner at `x`, `y`.
    pub(crate) fn quarter(&mut self, piece: Piece, which: Quarter, x: i32, y: i32, color: Color) {
        let (Piece::Disc(r) | Piece::Notch(r) | Piece::Ring(r, _)) = piece;
        if r <= 0 {
            return;
        }
        let ink = self.tint(color);
        let Renderer { pieces, textures, canvas, .. } = self;
        // Bounded by what a theme can ask for, which a preview of all of them is.
        if pieces.len() >= 128 && !pieces.contains_key(&piece) {
            pieces.clear();
        }
        let Some(tex) = pieces.entry(piece).or_insert_with(|| piece_texture(textures, piece)) else { return };
        tex.set_color_mod(ink.r, ink.g, ink.b);
        tex.set_alpha_mod(ink.a);
        let (sx, sy) = match which {
            TopLeft => (0, 0),
            TopRight => (r, 0),
            BottomLeft => (0, r),
            BottomRight => (r, r),
        };
        let side = r as u32;
        let _ = canvas.copy(tex, Rect::new(sx, sy, side, side), Rect::new(x, y, side, side));
        self.draws += 1;
        let shape = match piece {
            Piece::Disc(r) => pack(r, 0),
            Piece::Notch(r) => pack(r, -1),
            Piece::Ring(r, w) => pack(r, w),
        };
        self.mark([TAG_PIECE, pack(x, y), shape, bits(ink) ^ pack(sx, sy).rotate_left(9)]);
    }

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
        for (x, w, top, bottom, quarters) in [
            (a.x, left, tl, bl, (TopLeft, BottomLeft)),
            (x1 - right, right, tr, br, (TopRight, BottomRight)),
        ] {
            self.fill(x, a.y + top, w, a.h - top - bottom, color);
            let at_left = quarters.0 == TopLeft;
            for (r, y, which) in [(top, a.y, quarters.0), (bottom, y1 - bottom, quarters.1)] {
                let (corner, rest) = if at_left { (x, x + r) } else { (x + w - r, x) };
                self.quarter(Piece::Disc(r), which, corner, y, color);
                self.fill(rest, y, w - r, r, color);
            }
        }
    }

    /// A line `w` pixels wide just inside the edge of `a`, round at the corners.
    pub(crate) fn ring(&mut self, a: Area, r: i32, w: i32, color: Color) {
        let w = w.min(a.w / 2).min(a.h / 2);
        if w <= 0 {
            return;
        }
        let r = r.min(a.w / 2).min(a.h / 2);
        // Too tight a curve to have an inside is a square corner.
        let r = if r <= w { 0 } else { r };
        let (x1, y1) = (a.x + a.w, a.y + a.h);
        let end = r.max(w);
        self.fill(a.x + end, a.y, a.w - 2 * end, w, color);
        self.fill(a.x + end, y1 - w, a.w - 2 * end, w, color);
        self.fill(a.x, a.y + end, w, a.h - 2 * end, color);
        self.fill(x1 - w, a.y + end, w, a.h - 2 * end, color);
        for (which, x, y) in [
            (TopLeft, a.x, a.y),
            (TopRight, x1 - end, a.y),
            (BottomLeft, a.x, y1 - end),
            (BottomRight, x1 - end, y1 - end),
        ] {
            match r {
                0 => self.fill(x, y, w, w, color),
                _ => self.quarter(Piece::Ring(r, w), which, x, y, color),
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

fn piece_texture(textures: &'static TextureCreator<WindowContext>, piece: Piece) -> Option<Texture<'static>> {
    let (Piece::Disc(r) | Piece::Notch(r) | Piece::Ring(r, _)) = piece;
    let side = 2 * r as u32;
    let mut pixels = piece_mask(piece);
    let surface = Surface::from_data(&mut pixels, side, side, side * 4, PixelFormat::ABGR8888).ok()?;
    let mut tex = textures.create_texture_from_surface(&surface).ok()?;
    tex.set_blend_mode(BlendMode::Blend);
    Some(tex)
}

/// The pixels of a [`Piece`], as RGBA rows of a square `2r` on a side.
pub(crate) fn piece_mask(piece: Piece) -> Vec<u8> {
    let (Piece::Disc(r) | Piece::Notch(r) | Piece::Ring(r, _)) = piece;
    let mut disc = corner_mask(r);
    match piece {
        Piece::Disc(_) => {}
        Piece::Notch(_) => disc.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255 - *a),
        Piece::Ring(_, w) => {
            // The disc, less the one inside it.
            let inner = r - w;
            for (i, a) in disc.iter_mut().skip(3).step_by(4).enumerate() {
                let (x, y) = (i as i32 % (2 * r), i as i32 / (2 * r));
                let (dx, dy) = ((x - r) as f32 + 0.5, (y - r) as f32 + 0.5);
                let hole = (inner as f32 - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
                *a = a.saturating_sub((hole * 255.0).round() as u8);
            }
        }
    }
    disc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notch_is_what_a_corner_leaves_and_a_ring_is_a_corner_with_a_hole_in_it() {
        let r = 8;
        let at = |piece, x: usize, y: usize| piece_mask(piece)[(y * 2 * r as usize + x) * 4 + 3];
        for y in 0..16 {
            for x in 0..16 {
                assert_eq!(at(Piece::Disc(r), x, y) as i32 + at(Piece::Notch(r), x, y) as i32, 255);
                assert!(at(Piece::Ring(r, 2), x, y) <= at(Piece::Disc(r), x, y));
            }
        }
        // Outside, on the line, and in the middle.
        assert_eq!([at(Piece::Ring(r, 2), 0, 0), at(Piece::Ring(r, 2), 8, 8)], [0, 0]);
        assert!(at(Piece::Ring(r, 2), 8, 0) > 245);
    }
}

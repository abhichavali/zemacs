//! The few shapes of the chrome that are neither a rectangle nor a letter: the
//! slope where two parts of a slanted modeline meet, and the two signs on it, a
//! padlock and a branch.
//!
//! Drawn and not set as glyphs. The slopes of a "powerline" are characters of a
//! patched font, which most people have not got, and which are as tall as the font
//! says and not as the strip is; `◈` for "read only" is a character nobody has seen
//! anywhere else. Each is a white mask with the shape in its alpha, made once for
//! each size and inked as it is drawn, as a corner is.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Shape {
    /// The top left half of a box, cut from its top right corner to its bottom left.
    SlopeEnd,
    /// The other half.
    SlopeStart,
    Padlock,
    Branch,
}

impl Shape {
    /// How far inside the shape the point is, in pixels, for a box `w` by `h`:
    /// negative outside, and what [`mask`] makes an even edge of.
    fn inside(self, x: f32, y: f32, w: f32, h: f32) -> f32 {
        // The signs are drawn on a square of 16.
        let (u, v, scale) = (x * 16.0 / w, y * 16.0 / h, w / 16.0);
        let line = |x0: f32, y0: f32, x1: f32, y1: f32, thick: f32| {
            let (dx, dy) = (x1 - x0, y1 - y0);
            let t = (((u - x0) * dx + (v - y0) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            thick / 2.0 - (u - x0 - t * dx).hypot(v - y0 - t * dy)
        };
        let ring = |cx: f32, cy: f32, r: f32, thick: f32| thick / 2.0 - ((u - cx).hypot(v - cy) - r).abs();
        match self {
            Shape::SlopeEnd => (w - x - y * w / h) * h / w.hypot(h),
            Shape::SlopeStart => -Shape::SlopeEnd.inside(x, y, w, h),
            Shape::Padlock => {
                // The body, and over it half a ring on two legs.
                let (dx, dy) = ((u - 8.0).abs() - 3.6, (v - 10.4).abs() - 2.4);
                let body = 1.4 - (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0));
                let bow = if v < 5.6 { ring(8.0, 5.6, 2.7, 1.5) } else { f32::MIN };
                let legs = line(5.3, 5.6, 5.3, 8.0, 1.5).max(line(10.7, 5.6, 10.7, 8.0, 1.5));
                body.max(bow).max(legs) * scale
            }
            Shape::Branch => {
                let stem = line(4.6, 5.4, 4.6, 10.6, 1.4);
                let knots = ring(4.6, 3.6, 1.6, 1.4).max(ring(4.6, 12.4, 1.6, 1.4)).max(ring(11.4, 4.8, 1.6, 1.4));
                // Out of the stem, round a corner, up to the third knot.
                let turn = if u > 8.4 && v > 5.8 { ring(8.4, 5.8, 3.0, 1.4) } else { f32::MIN };
                let foot = line(4.9, 9.6, 8.4, 8.8, 1.4);
                stem.max(knots).max(foot).max(turn) * scale
            }
        }
    }
}

/// A shape as RGBA rows: white, with how much of each pixel it covers in the alpha.
pub(crate) fn shape_mask(shape: Shape, w: i32, h: i32) -> Vec<u8> {
    let mut pixels = vec![255u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let d = shape.inside(x as f32 + 0.5, y as f32 + 0.5, w as f32, h as f32);
            pixels[((y * w + x) * 4 + 3) as usize] = ((d + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    pixels
}

/// `image` without the clear margin round it, `h` pixels tall: how wide that is, and
/// its rows. Each pixel is the mean of what it covers. A texture a tenth of the size
/// it was uploaded at is one pixel in ten of it, and a logo has edges.
pub(crate) fn shrunk(image: &Image, h: i32) -> Option<(i32, Vec<u8>)> {
    let (iw, ih) = (image.width as usize, image.height as usize);
    let seen = |x: usize, y: usize| image.rgba.get((y * iw + x) * 4 + 3).is_some_and(|&a| a > 24);
    let (y0, y1) = ((0..ih).find(|&y| (0..iw).any(|x| seen(x, y)))?, (0..ih).rfind(|&y| (0..iw).any(|x| seen(x, y)))? + 1);
    let (x0, x1) = ((0..iw).find(|&x| (y0..y1).any(|y| seen(x, y)))?, (0..iw).rfind(|&x| (y0..y1).any(|y| seen(x, y)))? + 1);
    let h = h.max(1) as usize;
    let w = ((x1 - x0) * h / (y1 - y0)).max(1);
    let span = |i: usize, n: usize, from: usize, to: usize| {
        let a = from + i * (to - from) / n;
        a..(from + (i + 1) * (to - from) / n).max(a + 1)
    };
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            // Weighed by how solid each is, or the margin's black would be in the rim.
            let (mut sum, mut solid, mut n) = ([0u32; 3], 0u32, 0u32);
            for sy in span(y, h, y0, y1) {
                for sx in span(x, w, x0, x1) {
                    let p = &image.rgba[(sy * iw + sx) * 4..][..4];
                    let a = u32::from(p[3]);
                    (0..3).for_each(|i| sum[i] += u32::from(p[i]) * a);
                    solid += a;
                    n += 1;
                }
            }
            out.extend(sum.map(|c| (c / solid.max(1)) as u8));
            out.push((solid / n.max(1)) as u8);
        }
    }
    Some((w as i32, out))
}

impl Renderer {
    /// The logo at the size of a line or two of words, its top left at `x`, `y`:
    /// how wide that came out.
    pub(crate) fn draw_mark(&mut self, id: ImageId, image: &Image, x: i32, y: i32, h: i32) -> i32 {
        let solid = (self.alpha * 255.0) as u8;
        let Renderer { small_mark, textures, canvas, .. } = self;
        if small_mark.as_ref().is_none_or(|m| (m.0, m.1) != (id, h)) {
            let made = shrunk(image, h).and_then(|(w, mut pixels)| {
                let size = (w as u32, h as u32);
                let surface = Surface::from_data(&mut pixels, size.0, size.1, size.0 * 4, PixelFormat::ABGR8888).ok()?;
                let mut tex = textures.create_texture_from_surface(&surface).ok()?;
                tex.set_blend_mode(BlendMode::Blend);
                Some((w, tex))
            });
            *small_mark = Some((id, h, made));
        }
        let Some((_, _, Some((w, tex)))) = small_mark else { return 0 };
        let w = *w;
        tex.set_alpha_mod(solid);
        let _ = canvas.copy(tex, None, Rect::new(x, y, w as u32, h as u32));
        self.mark([id, pack(x, y), pack(w, h), u64::from(solid)]);
        self.draws += 1;
        w
    }

    /// `shape` in the box, in `color`.
    pub(crate) fn draw_shape(&mut self, shape: Shape, a: Area, color: Color) {
        let color = self.tint(color);
        if a.w <= 0 || a.h <= 0 || color.a == 0 {
            return;
        }
        let Renderer { shapes, textures, canvas, .. } = self;
        // A window dragged through every height would leave one of each behind.
        if shapes.len() >= 64 && !shapes.contains_key(&(shape, a.w, a.h)) {
            shapes.clear();
        }
        let slot = shapes.entry((shape, a.w, a.h)).or_insert_with(|| {
            let (w, h) = (a.w as u32, a.h as u32);
            let mut mask = shape_mask(shape, a.w, a.h);
            let surface = Surface::from_data(&mut mask, w, h, w * 4, PixelFormat::ABGR8888).ok()?;
            let mut tex = textures.create_texture_from_surface(&surface).ok()?;
            tex.set_blend_mode(BlendMode::Blend);
            Some(tex)
        });
        let Some(tex) = slot else { return };
        tex.set_color_mod(color.r, color.g, color.b);
        tex.set_alpha_mod(color.a);
        let _ = canvas.copy(tex, None, Rect::new(a.x, a.y, a.w as u32, a.h as u32));
        self.mark([TAG_SHAPE ^ shape as u64, pack(a.x, a.y), pack(a.w, a.h), bits(color)]);
        self.draws += 1;
    }
}

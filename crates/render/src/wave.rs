//! The wavy line under something that is wrong.
//!
//! One stretch of it is made, as an alpha mask, and each cell takes the piece that is
//! due where the cell is: a wave is the same wave however many cells it is under, and
//! a page of errors is one texture.

use super::*;

/// The mask, how long one wave of it is, and how wide and high it is, in pixels.
pub(crate) struct Wave {
    tex: Texture<'static>,
    long: i32,
    size: (i32, i32),
}

/// How much of the pixel at `x`, `y` a line `thick` pixels wide covers that goes up and
/// down once in `long` pixels, in a strip `h` high.
fn covered(x: i32, y: i32, long: f32, h: f32, thick: f32) -> f32 {
    let turn = (x as f32 + 0.5) / long * std::f32::consts::TAU;
    let high = (h - thick - 1.0) / 2.0;
    let slope = high * turn.cos() * std::f32::consts::TAU / long;
    let off = (y as f32 + 0.5 - h / 2.0 - high * turn.sin()).abs() / slope.hypot(1.0);
    (thick / 2.0 + 0.5 - off).clamp(0.0, 1.0)
}

impl Renderer {
    /// The line under the cell that is `w` wide from `x`, its lowest pixel above
    /// `foot`.
    pub(crate) fn draw_wave(&mut self, x: i32, foot: i32, w: i32, color: Color) {
        let color = self.tint(color);
        if w <= 0 || color.a == 0 {
            return;
        }
        let (long, h) = (self.pt(5).max(4), self.pt(3).max(3) + 1);
        let wide = long * (w / long + 2);
        let Renderer { wave, textures, canvas, density, .. } = self;
        if wave.as_ref().is_none_or(|m| m.long != long || m.size.1 != h || m.size.0 < wide) {
            let mut mask = vec![255u8; (wide * h * 4) as usize];
            for (i, px) in mask.chunks_exact_mut(4).enumerate() {
                let (px_x, px_y) = (i as i32 % wide, i as i32 / wide);
                px[3] = (covered(px_x, px_y, long as f32, h as f32, *density * 1.1) * 255.0).round() as u8;
            }
            *wave = Surface::from_data(&mut mask, wide as u32, h as u32, wide as u32 * 4, PixelFormat::ABGR8888)
                .ok()
                .and_then(|s| textures.create_texture_from_surface(&s).ok())
                .map(|mut tex| {
                    tex.set_blend_mode(BlendMode::Blend);
                    Wave { tex, long, size: (wide, h) }
                });
        }
        let Some(Wave { tex, .. }) = wave else { return };
        tex.set_color_mod(color.r, color.g, color.b);
        tex.set_alpha_mod(color.a);
        let from = Rect::new(x.rem_euclid(long), 0, w as u32, h as u32);
        let _ = canvas.copy(tex, from, Rect::new(x, foot - h, w as u32, h as u32));
        self.draws += 1;
        self.mark([TAG_WAVE, pack(x, foot), pack(w, h), bits(color)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cell after cell it is one line: the piece each takes ends where the next begins.
    #[test]
    fn a_wave_goes_on_from_one_cell_to_the_next_and_is_never_cut() {
        let (long, h, thick) = (10.0, 7.0, 2.2);
        for x in 0..40 {
            let column = |x: i32| (0..7).map(|y| covered(x, y, long, h, thick)).sum::<f32>();
            assert!((column(x) - column(x + 10)).abs() < 1e-3, "it repeats");
            assert!(column(x) > 1.5, "a gap at {x}");
            assert!((column(x) - column(x + 1)).abs() < 1.6, "a step at {x}");
        }
        assert!((0..10).all(|x| covered(x, -1, long, h, thick) == 0.0 && covered(x, 7, long, h, thick) == 0.0));
    }
}

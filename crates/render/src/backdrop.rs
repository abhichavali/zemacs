//! What is behind the text: the page's ground, and the look's backdrop on it.
//!
//! One function, [`Renderer::draw_ground`], paints any rectangle of a page as it
//! is with nothing on it. Everything that has to put the ground back (a pane
//! before its text, the row held at the edge of a sliding view, the edge a
//! scrolled page fades out at) asks it for that rectangle, and because the
//! picture belongs to the *sheet* and not to the rectangle, the piece it gets is
//! the piece that was there.
//!
//! The pictures are finished colours and not a translucent layer, and that is
//! what lets them be subtle. A dark theme's ground is a level of ten out of 255,
//! so everything a vignette can do to it is about six steps, and six steps
//! across a window are six visible rings. Working out the colour here means the
//! fraction that eight bits have no room for can be spread as noise, one level
//! high, which the eye takes for a smooth fall.
//!
//! Three kinds, none of them more than a few dozen blits a frame: light that falls
//! across the whole sheet, in one texture stretched over it, a pattern, in a tile
//! that repeats, and light put down in marks of one size, which is a tile across and
//! the whole of the sheet down.

use super::*;
use std::time::{Duration, Instant};
use zemacs_core::look::Backdrop;

/// The most pixels a picture of a whole sheet has. Light has no detail to lose,
/// so a big window gets the same picture stretched: 4 MB, and a few milliseconds
/// to make.
const MOST: i32 = 1_000_000;

/// How long a window must keep its size before the light is made again for it.
/// Until then the old one is stretched, so that dragging an edge stays smooth.
const SETTLE: Duration = Duration::from_millis(150);

/// Textures kept that the last frame did not use: the one a theme preview is coming
/// from, and a sheet or two that were on the screen a moment ago.
const KEEP: usize = 4;

/// Everything a picture is made from, so that two of them are the same picture
/// exactly when these are equal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Recipe {
    pub kind: Backdrop,
    /// Percent.
    pub strength: i32,
    pub bg: [f32; 3],
    pub fg: [f32; 3],
    pub accent: [f32; 3],
    /// Pixels to a point.
    pub density: f32,
    /// The sheet it falls across, in pixels. Nothing for a pattern, which is the
    /// same on every sheet.
    pub sheet: (i32, i32),
}

/// A picture on the graphics card.
pub(crate) struct Plate {
    recipe: Recipe,
    tex: Texture<'static>,
    /// How big it is.
    size: (i32, i32),
    /// The frame that used it last.
    used: Instant,
}

/// The page's colours, and the pictures made of them.
#[derive(Default)]
pub(crate) struct Grounds {
    pub bg: [f32; 3],
    pub fg: [f32; 3],
    pub accent: [f32; 3],
    plates: Vec<Plate>,
    /// What is drawn there in place of a picture of ours: an author's paint or a
    /// shader, `art.rs`'s business, and the colours of this frame for it.
    pub paint: Option<(std::sync::Arc<zemacs_paint::Paint>, art::Around<'static>)>,
    /// The sizes that sheets have just changed to, since when, and when each was last
    /// asked for. Every pane has its own, and a divider changes two at once.
    changed: Vec<((i32, i32), Instant, Instant)>,
}

/// Whether a backdrop is a tile that repeats, and so the same on every sheet.
fn is_pattern(kind: Backdrop) -> bool {
    matches!(kind, Backdrop::Dots | Backdrop::Grid | Backdrop::Scanlines | Backdrop::Paper | Backdrop::Pixels) || is_printed(kind)
}

/// Whether it is a pattern that changes down the sheet, whose tile is as tall as that.
fn is_printed(kind: Backdrop) -> bool {
    matches!(kind, Backdrop::Dither | Backdrop::Halftone)
}

impl Renderer {
    /// Paint `at`, a part of `sheet`, as the page is with nothing on it.
    ///
    /// The one door to the backdrop. It is given a rectangle and draws the look's
    /// answer there, so anything else that can fill a rectangle can stand in for
    /// these pictures without a caller knowing.
    pub(crate) fn draw_ground(&mut self, at: Area, sheet: Area) {
        if at.w <= 0 || at.h <= 0 {
            return;
        }
        if let Some((paint, around)) = self.grounds.paint.take() {
            self.draw_ground_paint(at, sheet, &paint, &around);
            self.grounds.paint = Some((paint, around));
            return;
        }
        let Some((recipe, i)) = self.recipe(sheet).and_then(|r| Some((r, self.plate(r)?))) else {
            return self.fill(at.x, at.y, at.w, at.h, rgb(self.grounds.bg));
        };
        let kind = recipe.kind;
        let solid = (self.alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        let Renderer { grounds, canvas, .. } = self;
        let Plate { tex, size, .. } = &mut grounds.plates[i];
        let size = *size;
        tex.set_alpha_mod(solid);
        let mut drawn = 0;
        if is_pattern(kind) {
            for (from, to) in tiles(at, sheet, size) {
                let _ = canvas.copy(tex, rect(from), rect(to));
                drawn += 1;
            }
        } else {
            // The part of the picture that lies over `at`, in fractions of its
            // own pixels: rounded, the row that is put back would be a hair off.
            let (sx, sy) = (size.0 as f32 / sheet.w as f32, size.1 as f32 / sheet.h as f32);
            let from = sdl3::render::FRect::new(
                (at.x - sheet.x) as f32 * sx,
                (at.y - sheet.y) as f32 * sy,
                at.w as f32 * sx,
                at.h as f32 * sy,
            );
            let _ = canvas.copy(tex, from, rect(at));
            drawn = 1;
        }
        self.draws += drawn;
        // The colours and the kind as well as the place: a theme that changes
        // only its backdrop has changed the frame.
        let c = |v: [f32; 3]| bits(rgb(v));
        self.mark([TAG_GROUND, pack(at.x, at.y), pack(at.w, at.h), pack(sheet.x, sheet.y)]);
        self.mark([
            TAG_GROUND ^ kind as u64,
            pack(recipe.strength, i32::from(solid)),
            c(recipe.bg) ^ c(recipe.fg).rotate_left(16),
            c(recipe.accent) ^ pack(size.0, size.1),
        ]);
    }

    /// What the look puts on `sheet`, or `None` for a plain page.
    fn recipe(&self, sheet: Area) -> Option<Recipe> {
        // One that a graphics card draws, without one, is the nearest of ours.
        let kind = self.look.backdrop.shader().map_or(self.look.backdrop, |(_, near)| near);
        let kind = if kind == Backdrop::Paint { Backdrop::Plain } else { kind };
        let strength = self.look.backdrop_strength;
        (kind != Backdrop::Plain && strength > 0 && sheet.w > 0 && sheet.h > 0).then(|| Recipe {
            kind,
            strength,
            bg: self.grounds.bg,
            fg: self.grounds.fg,
            accent: self.grounds.accent,
            density: self.density,
            sheet: match kind {
                k if is_printed(k) => (0, sheet.h),
                k if is_pattern(k) => (0, 0),
                _ => (sheet.w, sheet.h),
            },
        })
    }

    /// The one colour nearest to `sheet` at a place on it, for what can only be
    /// painted in one: the light there, and between the marks of a pattern.
    pub(crate) fn ground_at(&self, (x, y): (i32, i32), sheet: Area) -> [f32; 3] {
        match self.recipe(sheet).filter(|r| !is_pattern(r.kind)) {
            Some(r) => light_at(&r, (x - sheet.x, y - sheet.y)),
            None => self.grounds.bg,
        }
    }

    /// The ground under a round corner of radius `r`, in the square it leaves:
    /// [`Renderer::notch`], for something that was painted square over the page.
    pub(crate) fn notch_ground(&mut self, (x, y): (i32, i32), r: i32, (h, v): (i32, i32), sheet: Area) {
        if let Some((paint, around)) = self.grounds.paint.take() {
            self.notch_ground_paint((x, y), r, (h, v), sheet, &paint, &around);
            self.grounds.paint = Some((paint, around));
            return;
        }
        let tip = (x + h * (r - 1), y + v * (r - 1));
        let color = rgb(self.ground_at(tip, sheet));
        self.notch(x, y, r, (h, v), color);
    }

    /// Which of the plates has `recipe`, made if there is none.
    fn plate(&mut self, recipe: Recipe) -> Option<usize> {
        let now = self.motions.now();
        let plates = &mut self.grounds.plates;
        if let Some(i) = plates.iter().position(|p| p.recipe == recipe) {
            plates[i].used = now;
            return Some(i);
        }
        // The same light for another size of sheet will do while the window is
        // still being dragged.
        let near = plates.iter().position(|p| Recipe { sheet: recipe.sheet, ..p.recipe } == recipe);
        if let Some(i) = near {
            plates[i].used = now;
            let changed = &mut self.grounds.changed;
            // One that is no longer asked for was passed on the way to another.
            changed.retain(|c| now.duration_since(c.2) < 4 * SETTLE);
            let n = changed.iter().position(|c| c.0 == recipe.sheet).unwrap_or_else(|| {
                changed.push((recipe.sheet, now, now));
                changed.len() - 1
            });
            changed[n].2 = now;
            let been = now.duration_since(changed[n].1);
            if been < SETTLE {
                self.wake_in(SETTLE - been);
                return Some(i);
            }
            changed.remove(n);
        }
        let (size, mut pixels) = picture(&recipe);
        let (w, h) = (size.0 as u32, size.1 as u32);
        let surface = Surface::from_data(&mut pixels, w, h, w * 4, PixelFormat::ABGR8888).ok()?;
        let mut tex = self.textures.create_texture_from_surface(&surface).ok()?;
        tex.set_blend_mode(BlendMode::Blend);
        // Nearest, so that the noise stays noise. Smoothed out, it would be the
        // rings it is there to hide.
        tex.set_nearest();
        let plates = &mut self.grounds.plates;
        // Never one that is on the screen: with more panes than are kept, each would be
        // drawn again for every frame.
        let idle = |p: &Plate| p.used < now;
        while plates.iter().filter(|p| idle(p)).count() >= KEEP {
            let oldest = (0..plates.len()).min_by_key(|&i| plates[i].used).unwrap_or(0);
            plates.remove(oldest);
        }
        plates.push(Plate { recipe, tex, size, used: now });
        Some(plates.len() - 1)
    }

    /// Fade out what has been drawn over the margin at the top of a page, so that
    /// a line scrolled halfway off goes under the edge of the window instead of
    /// being cut along a line that is not there.
    pub(crate) fn fade_top(&mut self, x: i32, w: i32, from: i32, to: i32, sheet: Area) {
        let steps = (to - from).clamp(0, 12);
        for i in 0..steps {
            let y = |i: i32| from + (to - from) * i / steps;
            let solid = 1.0 - i as f32 / steps as f32;
            self.faded(solid, |r| r.draw_ground(Area { x, y: y(i), w, h: y(i + 1) - y(i) }, sheet));
        }
    }
}

fn rect(a: Area) -> Rect {
    Rect::new(a.x, a.y, a.w.max(0) as u32, a.h.max(0) as u32)
}

/// The pieces of a tile `size` big that cover `at`, where the first tile lies in
/// the corner of `sheet`: from where in the tile, and to where.
pub(crate) fn tiles(at: Area, sheet: Area, size: (i32, i32)) -> Vec<(Area, Area)> {
    let along = |from: i32, len: i32, origin: i32, side: i32| -> Vec<(i32, i32, i32)> {
        let (mut out, mut x) = (Vec::new(), from);
        while x < from + len {
            let into = (x - origin).rem_euclid(side);
            let w = (side - into).min(from + len - x);
            out.push((into, x, w));
            x += w;
        }
        out
    };
    let cols = along(at.x, at.w, sheet.x, size.0.max(1));
    let rows = along(at.y, at.h, sheet.y, size.1.max(1));
    let mut out = Vec::with_capacity(cols.len() * rows.len());
    for &(sy, dy, h) in &rows {
        for &(sx, dx, w) in &cols {
            out.push((Area { x: sx, y: sy, w, h }, Area { x: dx, y: dy, w, h }));
        }
    }
    out
}

// --- the pictures ----------------------------------------------------------

/// The size of the picture `recipe` asks for, and its pixels as RGBA rows.
pub(crate) fn picture(recipe: &Recipe) -> ((i32, i32), Vec<u8>) {
    let ((w, h), colour): (_, Box<dyn Fn(i32, i32) -> [f32; 3]>) = match is_pattern(recipe.kind) {
        true => pattern(recipe),
        false => light(recipe),
    };
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let c = colour(x, y);
            // One threshold for all three channels, or the noise is coloured.
            let t = noise(x, y);
            pixels.extend(c.map(|v| (v.clamp(0.0, 1.0) * 255.0 + t).floor().min(255.0) as u8));
            pixels.push(255);
        }
    }
    ((w, h), pixels)
}

/// How bright a colour looks, which decides what "lighter" can mean on it.
fn level(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

fn is_dark(c: [f32; 3]) -> bool {
    level(c) < 0.5
}

const BLACK: [f32; 3] = [0.0; 3];
const WHITE: [f32; 3] = [1.0; 3];

type Paint = Box<dyn Fn(i32, i32) -> [f32; 3]>;

/// Light across the whole sheet.
fn light(r: &Recipe) -> ((i32, i32), Paint) {
    let (sw, sh) = (r.sheet.0.max(1), r.sheet.1.max(1));
    let step = ((i64::from(sw) * i64::from(sh)) as f32 / MOST as f32).sqrt().ceil().max(1.0) as i32;
    let size = ((sw + step - 1) / step, (sh + step - 1) / step);
    // 1 at the strength the setting starts at, 2 at full.
    let k = r.strength as f32 / 50.0;
    let (bg, fg, accent, dark) = (r.bg, r.fg, r.accent, is_dark(r.bg));
    // How far a dark ground can go down: one that is nearly black needs most of
    // the way for it to show at all, and one that is slate would be left with a
    // hole in it.
    let fall = (0.44 - level(bg)).clamp(0.2, 0.42) * k;
    let at = move |x: i32, y: i32| ((x as f32 + 0.5) / size.0 as f32, (y as f32 + 0.5) / size.1 as f32);
    let paint: Paint = match r.kind {
        Backdrop::Gradient => {
            // With a little of the accent in it, or a dark theme's goes to grey.
            let top = match dark {
                true => mix(bg, mix(fg, accent, 0.45), 0.055 * k),
                // Not all the way, or a cream page is a white one at the top.
                false => mix(bg, WHITE, 0.25 * k),
            };
            let foot = match dark {
                true => mix(bg, BLACK, 0.8 * fall),
                false => mix(bg, mix(fg, accent, 0.5), 0.06 * k),
            };
            Box::new(move |x, y| mix(top, foot, at(x, y).1))
        }
        Backdrop::Vignette => {
            // The middle comes up as well as the corners going down: a ground
            // that is nearly black has no room to go down in.
            let middle = if dark { mix(bg, fg, 0.03 * k) } else { mix(bg, WHITE, 0.2 * k) };
            let corner = if dark { mix(bg, BLACK, fall) } else { mix(bg, fg, 0.09 * k) };
            Box::new(move |x, y| {
                let (u, v) = at(x, y);
                let d = (2.0 * u - 1.0).hypot(2.0 * v - 1.0) / std::f32::consts::SQRT_2;
                mix(middle, corner, smooth((d - 0.25) / 0.75))
            })
        }
        _ => {
            let most = if dark { 0.105 } else { 0.10 } * k;
            Box::new(move |x, y| {
                let (u, v) = at(x, y);
                // A hill of light whose top is a little under the foot.
                let (dx, dy) = ((u - 0.5) / 0.55, (1.08 - v) / 0.50);
                mix(bg, accent, most * (-(dx * dx + dy * dy)).exp())
            })
        }
    };
    (size, paint)
}

/// The light on one pixel of the sheet.
fn light_at(r: &Recipe, (x, y): (i32, i32)) -> [f32; 3] {
    let ((w, h), paint) = light(r);
    let on = |v: i32, len: i32, n: i32| {
        let len = len.max(1);
        (i64::from(v.clamp(0, len - 1)) * i64::from(n) / i64::from(len)) as i32
    };
    paint(on(x, r.sheet.0, w), on(y, r.sheet.1, h))
}

/// A pattern, in a tile that meets itself on every side.
fn pattern(r: &Recipe) -> ((i32, i32), Paint) {
    let k = r.strength as f32 / 50.0;
    let (bg, fg, accent, dark) = (r.bg, r.fg, r.accent, is_dark(r.bg));
    let pt = |n: f32| ((n * r.density).round() as i32).max(1);
    // Many periods to a tile, so that a window is a dozen blits.
    let tile = |period: i32| period * (480 / period).max(1);
    // How much of the other colour there is at a share `v` of the way down a printed
    // one: none for a third of it, or the squares would be under the first lines too,
    // and never so much that they are the ground and the page is the marks.
    let share = |v: f32| smooth((v - 0.3) / 0.7) * 0.5;
    let foot = if dark { mix(bg, mix(fg, accent, 0.5), 0.085 * k) } else { mix(bg, mix(fg, accent, 0.3), 0.10 * k) };
    let tall = r.sheet.1.max(1);
    match r.kind {
        Backdrop::Dither => {
            let cell = pt(2.0);
            const ORDER: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
            (
                (tile(cell * 4), tall),
                Box::new(move |x, y| {
                    let (cx, cy) = (x / cell, y / cell);
                    let due = (f32::from(ORDER[((cy & 3) * 4 + (cx & 3)) as usize]) + 0.5) / 16.0;
                    if share((cy * cell) as f32 / tall as f32) > due { foot } else { bg }
                }),
            )
        }
        Backdrop::Halftone => {
            let period = pt(7.0);
            let turn = std::f32::consts::TAU / period as f32;
            (
                (tile(period), tall),
                Box::new(move |x, y| {
                    let (u, v) = ((x as f32 + 0.5) * turn, (y as f32 + 0.5) * turn);
                    // Two lattices, one in the gaps of the other: the lines slope.
                    let high = 0.5 + 0.5 * u.cos() * v.cos();
                    let want = share(y as f32 / tall as f32);
                    let soft = 2.2 / period as f32;
                    mix(bg, foot, if want <= 0.0 { 0.0 } else { ((high - (1.0 - want)) / soft + 0.5).clamp(0.0, 1.0) })
                }),
            )
        }
        Backdrop::Pixels => {
            let period = pt(3.0).max(3);
            let line = (r.density * 0.5).round().max(1.0) as i32;
            let gone = if dark { mix(bg, BLACK, 0.36 * k) } else { mix(bg, fg, 0.05 * k) };
            let lit = if dark { mix(bg, mix(fg, accent, 0.5), 0.03 * k) } else { bg };
            let side = tile(period);
            ((side, side), Box::new(move |x, y| if x % period < line || y % period < line { gone } else { lit }))
        }
        Backdrop::Dots => {
            let period = pt(16.0);
            let ink = mix(bg, fg, 0.13 * k);
            let radius = 0.8 * r.density;
            let side = tile(period);
            (
                (side, side),
                Box::new(move |x, y| {
                    let from = |v: i32| (v % period) as f32 + 0.5 - period as f32 / 2.0;
                    let covered = (radius - from(x).hypot(from(y)) + 0.5).clamp(0.0, 1.0);
                    mix(bg, ink, covered)
                }),
            )
        }
        Backdrop::Grid => {
            let period = pt(24.0);
            let line = (r.density * 0.5).round().max(1.0) as i32;
            let ink = mix(bg, mix(fg, accent, 0.4), 0.075 * k);
            let side = tile(period);
            ((side, side), Box::new(move |x, y| if x % period < line || y % period < line { ink } else { bg }))
        }
        Backdrop::Scanlines => {
            // A dark row and two lit ones, which on a display with a pixel to a
            // point is as fine as it can be.
            let period = pt(3.0).max(3);
            let gap = (period / 3).max(1);
            let lit = if dark { mix(bg, mix(fg, accent, 0.5), 0.035 * k) } else { bg };
            let gone = if dark { mix(bg, BLACK, 0.40 * k) } else { mix(bg, fg, 0.05 * k) };
            // No wider than it need be: every row is one colour.
            ((256, tile(period)), Box::new(move |_, y| if y % period < gap { gone } else { lit }))
        }
        _ => {
            let side = 512;
            let towards = if dark { fg } else { mix(fg, accent, 0.2) };
            let grain = (r.density.round() as i32).max(1);
            (
                (side, side),
                Box::new(move |x, y| {
                    // Fibres are longer than they are wide, and a sheet is a
                    // little cloudy when it is held up.
                    let fine = noise(x / grain, y / grain) - 0.5;
                    let fibre = cloud(x, y, side, 64, 128) - 0.5;
                    let mottle = cloud(x, y, side, 7, 9) + cloud(x, y, side, 17, 13) - 1.0;
                    let v = 0.032 * fine + 0.030 * fibre + 0.008 * mottle;
                    let at = if dark { v + 0.018 } else { v + 0.026 };
                    if at >= 0.0 { mix(bg, towards, at * k) } else { mix(bg, if dark { BLACK } else { WHITE }, -at * k * 4.0) }
                }),
            )
        }
    }
}

/// 0 to 1 with no corner at either end.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A number from 0 up to 1 for a pixel, the same one every time.
fn noise(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    (h ^ (h >> 15)) as f32 / 4_294_967_296.0
}

/// Noise with a grain of `side / across` by `side / down` pixels, that meets
/// itself at the edges of a tile `side` big.
fn cloud(x: i32, y: i32, side: i32, across: i32, down: i32) -> f32 {
    let (fx, fy) = (x as f32 * across as f32 / side as f32, y as f32 * down as f32 / side as f32);
    let (ix, iy) = (fx as i32, fy as i32);
    let (tx, ty) = (smooth(fx.fract()), smooth(fy.fract()));
    let n = |dx: i32, dy: i32| noise((ix + dx) % across + 1000 * across, (iy + dy) % down + 1000 * down);
    let row = |dy: i32| n(0, dy) + (n(1, dy) - n(0, dy)) * tx;
    row(0) + (row(1) - row(0)) * ty
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe(kind: Backdrop, strength: i32, light: bool) -> Recipe {
        let (bg, fg) = ([0.04, 0.035, 0.07], [0.93, 0.91, 0.98]);
        let (bg, fg) = if light { (fg, bg) } else { (bg, fg) };
        Recipe { kind, strength, bg, fg, accent: [1.0, 0.42, 0.8], density: 2.0, sheet: if is_pattern(kind) && !is_printed(kind) { (0, 0) } else { (300, 200) } }
    }

    const ALL: [Backdrop; 10] = [
        Backdrop::Dither,
        Backdrop::Halftone,
        Backdrop::Pixels,
        Backdrop::Gradient,
        Backdrop::Vignette,
        Backdrop::Glow,
        Backdrop::Dots,
        Backdrop::Grid,
        Backdrop::Scanlines,
        Backdrop::Paper,
    ];

    /// The promise on the setting: whatever a theme picks, the words stay
    /// readable. Measured as contrast, the way WCAG does it: for body text against
    /// the worst pixel of the picture, and for the dimmest thing drawn on a page
    /// against the worst piece of it as big as a letter's middle. One dot is not
    /// what a comment is read against.
    #[test]
    fn text_is_readable_on_every_pixel_of_every_backdrop_at_full_strength() {
        let lum = |c: [f32; 3]| {
            let l = |v: f32| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * l(c[0]) + 0.7152 * l(c[1]) + 0.0722 * l(c[2])
        };
        let contrast = |a: [f32; 3], b: [f32; 3]| {
            let (a, b) = (lum(a).max(lum(b)), lum(a).min(lum(b)));
            (a + 0.05) / (b + 0.05)
        };
        for kind in ALL {
            for light in [false, true] {
                let r = recipe(kind, 100, light);
                let dim = mix(r.bg, r.fg, 0.5);
                let ((w, h), pixels) = picture(&r);
                let at = |x: i32, y: i32| {
                    let i = ((y * w + x) * 4) as usize;
                    [pixels[i], pixels[i + 1], pixels[i + 2]].map(|v| f32::from(v) / 255.0)
                };
                for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
                    let c = at(x, y);
                    assert!(contrast(r.fg, c) > 7.0, "{kind:?} light={light}: {c:?}");
                }
                const SIDE: i32 = 12;
                for (x, y) in (0..h / SIDE).flat_map(|y| (0..w / SIDE).map(move |x| (x * SIDE, y * SIDE))) {
                    let mut c = [0.0; 3];
                    for (dx, dy) in (0..SIDE).flat_map(|dy| (0..SIDE).map(move |dx| (dx, dy))) {
                        let one = at(x + dx, y + dy);
                        (0..3).for_each(|i| c[i] += one[i] / (SIDE * SIDE) as f32);
                    }
                    // Within a third of what it is on the bare ground.
                    let (here, bare) = (contrast(dim, c), contrast(dim, r.bg));
                    assert!(here > bare * 0.66, "{kind:?} light={light}: {here} on {c:?}, {bare} on the ground");
                }
            }
        }
    }

    #[test]
    fn every_backdrop_shows_and_is_stronger_when_more_is_asked_for() {
        for kind in ALL {
            for light in [false, true] {
                // How far the picture gets from the bare ground at its furthest.
                let far = |strength: i32| {
                    let r = recipe(kind, strength, light);
                    let ground = r.bg.map(|v| (v * 255.0) as i32);
                    let (_, pixels) = picture(&r);
                    pixels
                        .chunks_exact(4)
                        .map(|px| (0..3).map(|i| (i32::from(px[i]) - ground[i]).abs()).max().unwrap())
                        .max()
                        .unwrap()
                };
                let (half, full) = (far(50), far(100));
                assert!(half >= 4, "{kind:?} light={light} cannot be seen: {half}");
                assert!(full > half, "{kind:?} light={light}: {half} and then {full}");
            }
        }
    }

    /// What puts a row back exactly as it was: any rectangle of the page gets the
    /// pixels the whole page has there.
    #[test]
    fn a_piece_of_a_pattern_is_the_piece_that_was_there() {
        let sheet = Area { x: 13, y: 7, w: 1000, h: 700 };
        let size = (48, 30);
        let over = |at: Area| {
            let mut from = HashMap::new();
            for (s, d) in tiles(at, sheet, size) {
                assert_eq!((s.w, s.h), (d.w, d.h));
                assert!(s.x >= 0 && s.y >= 0 && s.x + s.w <= size.0 && s.y + s.h <= size.1, "{s:?}");
                for y in 0..d.h {
                    for x in 0..d.w {
                        let twice = from.insert((d.x + x, d.y + y), (s.x + x, s.y + y));
                        assert!(twice.is_none(), "drawn twice at {},{}", d.x + x, d.y + y);
                    }
                }
            }
            from
        };
        let whole = over(sheet);
        assert_eq!(whole.len(), 700_000);
        let part = over(Area { x: 100, y: 333, w: 500, h: 51 });
        assert_eq!(part.len(), 500 * 51);
        assert!(part.iter().all(|(at, from)| whole[at] == *from));
    }

    #[test]
    fn a_tile_meets_itself_and_a_big_window_costs_no_more_than_a_small_one() {
        for kind in [Backdrop::Dots, Backdrop::Grid, Backdrop::Scanlines, Backdrop::Pixels] {
            let r = recipe(kind, 100, false);
            let ((w, h), colour) = pattern(&r);
            assert!((0..w.min(h)).all(|i| colour(i, 0) == colour(i, h) && colour(0, i % h) == colour(w, i % h)), "{kind:?}");
        }
        let big = Recipe { sheet: (5120, 2880), ..recipe(Backdrop::Glow, 50, false) };
        let ((w, h), _) = light(&big);
        assert!(w * h <= MOST, "{w}x{h}");
        assert!((w as f32 / h as f32 - 5120.0 / 2880.0).abs() < 0.01);
    }

    /// What a float's corners are given back is what the picture has there, or they
    /// are dark notches in a glow.
    #[test]
    fn the_light_at_a_place_is_the_pictures_there() {
        for kind in [Backdrop::Gradient, Backdrop::Vignette, Backdrop::Glow] {
            for big in [(300, 200), (2600, 1700)] {
                let r = Recipe { sheet: big, ..recipe(kind, 100, false) };
                let ((w, h), pixels) = picture(&r);
                for (x, y) in [(0, 0), (big.0 - 1, 0), (big.0 / 2, big.1 - 1), (big.0 - 1, big.1 - 1)] {
                    let (px, py) = (x * w / big.0, y * h / big.1);
                    let there = &pixels[((py * w + px) * 4) as usize..][..3];
                    for (one, all) in light_at(&r, (x, y)).iter().zip(there) {
                        assert!((one * 255.0 - f32::from(*all)).abs() <= 1.0, "{kind:?} at {x}, {y}");
                    }
                }
                assert_eq!(light_at(&r, (-40, 9999)), light_at(&r, (0, big.1 - 1)), "off the sheet is its edge");
            }
        }
    }
}

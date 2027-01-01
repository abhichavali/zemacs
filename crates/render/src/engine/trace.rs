//! Outlines filled in: a path as a texture of how solid it is at each pixel, made
//! once and kept for as long as it is drawn.
//!
//! By `tiny_skia`, on the processor, for both painters, so a curve is the same to
//! the byte with a graphics card and without. The other way is to cut a path into
//! triangles, whose edges the card then has to smooth by drawing everything four
//! times over; a path that stands still, which nearly all do, would cost that in
//! every frame and here costs nothing after the first.
//!
//! ponytail: a path that changes shape in every frame is filled in again in every
//! frame, at about a millisecond for half a million pixels. A page of large ones
//! moving at once would want them cut up on the card.

use super::{Texture, TextureCreator};
use sdl3::video::WindowContext;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use tiny_skia::{FillRule, Mask, PathBuilder, Stroke, StrokeDash, Transform};
use zemacs_paint::{Affine, Cap, Join, Path, Point, Seg, Side, F};

/// A line along an outline, in the drawing's units.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Pen {
    pub width: F,
    pub cap: Cap,
    pub join: Join,
    pub side: Side,
    pub dashes: Vec<F>,
    pub offset: F,
    pub trim: [F; 2],
}

/// An outline filled in: its texture, and where its first pixel is from the whole
/// pixel its origin is in.
pub(crate) struct Trace {
    pub tex: Texture<'static>,
    x: i32,
    y: i32,
}

impl Trace {
    /// Where it goes when its drawing is put on the screen by `out`.
    pub(crate) fn at(&self, out: &Affine) -> [f32; 4] {
        let (w, h) = self.tex.size();
        [out.0[4].floor() + self.x as f32, out.0[5].floor() + self.y as f32, w as f32, h as f32]
    }
}

/// Every outline drawn lately, by what it is.
#[derive(Default)]
pub(crate) struct Traces {
    all: HashMap<u64, (Option<Trace>, u64)>,
    frame: u64,
}

impl Traces {
    pub(crate) fn begin(&mut self) {
        self.frame += 1;
    }

    /// Let go of what has not been drawn for a second or so, and of what there is
    /// far too much of.
    pub(crate) fn end(&mut self) {
        let (frame, many) = (self.frame, self.all.len() > 2000);
        self.all.retain(|_, t| frame - t.1 < if many { 1 } else { 60 });
    }

    /// `path` filled in, or a line along it, as large as `out` makes it, and no
    /// more of it than is within `most` pixels each way of the frame.
    pub(crate) fn of(&mut self, textures: &TextureCreator<WindowContext>, path: &Path, pen: Option<&Pen>, out: &Affine, most: (u32, u32)) -> Option<&Trace> {
        let [a, b, c, d, e, f] = out.0;
        // Its place within a pixel changes its edges, and is told apart to an
        // eighth of one: closer than that nobody sees.
        let part = |v: f32| (v - v.floor()) * 8.0;
        let (px, py) = (part(e).floor() / 8.0, part(f).floor() / 8.0);
        let mut key = std::collections::hash_map::DefaultHasher::new();
        (path, pen).hash(&mut key);
        [a, b, c, d, px, py].map(f32::to_bits).hash(&mut key);
        let place = Transform::from_row(a, b, c, d, px, py);
        // One larger than the window is cut to it, and is another when it moves.
        let origin = (e.floor() as i32, f.floor() as i32);
        let frame = self.frame;
        let shape = |path: &Path| build(path);
        let window = (-origin.0, -origin.1, most.0 as i32, most.1 as i32);
        let mut whole = None;
        let size = out.size().max(1e-3);
        let quick = path.flatten(1.0 / size).bounds();
        let wide = pen.map_or(0.0, |p| p.width.0 * 4.0);
        let [_, _, w, h] = out.bounds([quick[0] - wide, quick[1] - wide, quick[2] + 2.0 * wide, quick[3] + 2.0 * wide]);
        if w > 2.0 * most.0 as f32 || h > 2.0 * most.1 as f32 {
            origin.hash(&mut key);
            whole = Some(window);
        }
        let entry = self.all.entry(key.finish()).or_insert_with(|| {
            let made = shape(path).and_then(|p| filled(&p, pen, place, size, whole)).and_then(|(mask, x, y)| {
                let (w, h) = (mask.width(), mask.height());
                let px: Vec<u8> = mask.data().iter().flat_map(|a| [255, 255, 255, *a]).collect();
                Some(Trace { tex: textures.from_pixels(&px, (w, h), w * 4)?, x, y })
            });
            (made, frame)
        });
        entry.1 = frame;
        entry.0.as_ref()
    }
}

fn build(path: &Path) -> Option<tiny_skia::Path> {
    let mut b = PathBuilder::new();
    let p = |q: &Point| (q[0].v(), q[1].v());
    let mut open = false;
    let mut start = (0.0, 0.0);
    for s in &path.0 {
        if !open && !matches!(s, Seg::Move(_) | Seg::Close) {
            b.move_to(start.0, start.1);
            open = true;
        }
        match s {
            Seg::Move(q) => {
                start = p(q);
                b.move_to(start.0, start.1);
                open = true;
            }
            Seg::Line(q) => b.line_to(p(q).0, p(q).1),
            Seg::Quad(c, q) => b.quad_to(p(c).0, p(c).1, p(q).0, p(q).1),
            Seg::Cubic(c, d, q) => b.cubic_to(p(c).0, p(c).1, p(d).0, p(d).1, p(q).0, p(q).1),
            Seg::Close => {
                b.close();
                open = false;
            }
        }
    }
    b.finish()
}

/// The contours of a path one by one.
fn contours(path: &tiny_skia::Path) -> Vec<tiny_skia::Path> {
    use tiny_skia::PathSegment as S;
    let mut out = Vec::new();
    let mut b = PathBuilder::new();
    for s in path.segments() {
        match s {
            S::MoveTo(p) => {
                out.extend(std::mem::replace(&mut b, PathBuilder::new()).finish());
                b.move_to(p.x, p.y);
            }
            S::LineTo(p) => b.line_to(p.x, p.y),
            S::QuadTo(c, p) => b.quad_to(c.x, c.y, p.x, p.y),
            S::CubicTo(c, d, p) => b.cubic_to(c.x, c.y, d.x, d.y, p.x, p.y),
            S::Close => b.close(),
        }
    }
    out.extend(b.finish());
    out
}

fn length(path: &tiny_skia::Path) -> f32 {
    use tiny_skia::PathSegment as S;
    let pt = |p: tiny_skia::Point| [p.x.into(), p.y.into()];
    let segs = path.segments().map(|s| match s {
        S::MoveTo(p) => Seg::Move(pt(p)),
        S::LineTo(p) => Seg::Line(pt(p)),
        S::QuadTo(c, p) => Seg::Quad(pt(c), pt(p)),
        S::CubicTo(c, d, p) => Seg::Cubic(pt(c), pt(d), pt(p)),
        S::Close => Seg::Close,
    });
    Path(segs.collect()).flatten(0.05).length()
}

/// The outline of a line along `path`.
fn stroked(path: &tiny_skia::Path, pen: &Pen, size: f32) -> Option<tiny_skia::Path> {
    let mut path = path.clone();
    let [from, to] = pen.trim.map(|t| t.0.clamp(0.0, 1.0));
    if (from, to) != (0.0, 1.0) {
        if to <= from {
            return None;
        }
        // The part of each contour there is to be, as one dash of that length.
        let mut b = PathBuilder::new();
        for c in contours(&path) {
            let long = length(&c);
            let (on, off) = ((to - from) * long, 2.0 * long);
            let part = StrokeDash::new(vec![on.max(1e-3), off], on + off - from * long).and_then(|d| c.dash(&d, size));
            part.iter().for_each(|p| b.push_path(p));
        }
        path = b.finish()?;
    }
    let dashes: Vec<f32> = pen.dashes.iter().map(|d| d.0.max(0.0)).collect();
    if dashes.iter().sum::<f32>() > 0.0 {
        // An odd number goes round twice, as in SVG.
        let twice = if dashes.len() % 2 == 1 { [dashes.clone(), dashes].concat() } else { dashes };
        path = path.dash(&StrokeDash::new(twice, pen.offset.0)?, size)?;
    }
    let stroke = Stroke {
        width: pen.width.0 * if pen.side == Side::Middle { 1.0 } else { 2.0 },
        miter_limit: 4.0,
        line_cap: match pen.cap {
            Cap::Butt => tiny_skia::LineCap::Butt,
            Cap::Round => tiny_skia::LineCap::Round,
            Cap::Square => tiny_skia::LineCap::Square,
        },
        line_join: match pen.join {
            Join::Miter => tiny_skia::LineJoin::Miter,
            Join::Round => tiny_skia::LineJoin::Round,
            Join::Bevel => tiny_skia::LineJoin::Bevel,
        },
        dash: None,
    };
    path.stroke(&stroke, size)
}

/// As far from the corner of the window as a part of a shape may be, in pixels.
///
/// ponytail: one that reaches further is not drawn at all. Cutting it at the edge would
/// be a clipper for curves, for a shape nobody has asked for.
const FAR: f32 = 1e6;

/// How solid it is, and where the first pixel of that is.
fn filled(path: &tiny_skia::Path, pen: Option<&Pen>, place: Transform, size: f32, window: Option<(i32, i32, i32, i32)>) -> Option<(Mask, i32, i32)> {
    let line = match pen {
        Some(pen) => Some(stroked(path, pen, size)?),
        None => None,
    };
    let shown = line.as_ref().unwrap_or(path).clone().transform(place)?;
    let b = shown.bounds();
    // Further away than any screen, the numbers run out in the filling of it, and that
    // ends the program.
    if [b.left(), b.top(), b.right(), b.bottom()].iter().any(|n| !n.is_finite() || n.abs() > FAR) {
        return None;
    }
    let (mut x0, mut y0) = (b.left().floor() as i32, b.top().floor() as i32);
    let (mut x1, mut y1) = (b.right().ceil() as i32 + 1, b.bottom().ceil() as i32 + 1);
    if let Some((x, y, w, h)) = window {
        (x0, y0, x1, y1) = (x0.max(x), y0.max(y), x1.min(x + w), y1.min(y + h));
    }
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
    let to = Transform::from_translate(-x0 as f32, -y0 as f32);
    let mut mask = Mask::new(w, h)?;
    mask.fill_path(&shown, FillRule::Winding, true, to);
    if let Some(side) = pen.map(|p| p.side).filter(|s| *s != Side::Middle) {
        let mut within = Mask::new(w, h)?;
        within.fill_path(&path.clone().transform(place)?, FillRule::Winding, true, to);
        for (m, i) in mask.data_mut().iter_mut().zip(within.data()) {
            let keep = if side == Side::Inside { *i } else { 255 - i };
            *m = (u16::from(*m) * u16::from(keep) / 255) as u8;
        }
    }
    Some((mask, x0, y0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_from_here_to_the_moon_is_not_drawn_and_ends_nothing() {
        let line = |to: f32| {
            let mut b = PathBuilder::new();
            b.move_to(0.0, 0.0);
            b.line_to(to, 10.0);
            b.line_to(0.0, 20.0);
            b.finish().unwrap()
        };
        let drawn = |to| filled(&line(to), None, Transform::identity(), 1.0, Some((0, 0, 50, 50))).is_some();
        assert!(drawn(40.0) && drawn(50_000.0));
        assert!(!drawn(1e9) && !drawn(3e30));
    }
}

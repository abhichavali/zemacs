//! A shape written down as numbers, which is all a shader or `soft.rs` is told of
//! it, and the calls that write layers, glass and programs down.
//!
//! A record is rows of four:
//!
//! | row | in it |
//! |---|---|
//! | 0 | form, paint, how many stops, pixels to one unit (0: ask the card) |
//! | 1 | middle of the box, half its width and height (less than 0: no box) |
//! | 2 | its corners from the top left |
//! | 3 | the band of distances from the edge that is filled, blur, how solid |
//! | 4 | the colour; or a gradient's geometry; or the part of a texture |
//! | 5 | a gradient's spread; a shadow's box; a texture's repeat, kind and margin |
//! | 6 | a shadow's corners; or a gradient's stops, and then where they are |

use super::{List, Op, Patch, Texture, WindowCanvas};
use sdl3::rect::Rect;
use zemacs_paint::{fit_radii, Affine, Blend, Paint, Print, Rgba, Spread, Stop, F};

#[derive(Clone, Copy)]
pub(crate) enum Form<'a> {
    /// The part of a box from `band.0` to `band.1` out of its edge: from far
    /// within to 0 for all of it, from -2 to 0 for a border two wide inside it.
    Box { at: [f32; 4], radii: [f32; 4], band: (f32, f32) },
    /// A blurred box, where `over` is not. Blur is the width of the curve.
    Shadow { over: Option<([f32; 4], [f32; 4])>, at: [f32; 4], radii: [f32; 4], blur: f32 },
    /// What is in `at` and not in the blurred `hole`.
    Inset { at: [f32; 4], radii: [f32; 4], hole: [f32; 4], hole_radii: [f32; 4], blur: f32 },
    /// As solid as the texture is, laid at a place in *pixels*.
    Mask { tex: &'a Texture<'static>, at: [f32; 4] },
    /// The same at a place on the drawing, and so turned and stretched with it.
    Print { tex: &'a Texture<'static>, at: [f32; 4] },
}

impl Form<'_> {
    pub(crate) fn full(at: [f32; 4], radii: [f32; 4]) -> Self {
        Form::Box { at, radii, band: (-FAR, 0.0) }
    }
}

/// Further than any edge is from any point.
pub(crate) const FAR: f32 = 1e6;

pub(crate) enum Fill<'a> {
    Ink(Rgba),
    /// A paint, and the box it is measured on. Images and programs are the
    /// caller's to turn into something else.
    Paint(&'a Paint, [f32; 4]),
    /// A texture: which place on the drawing the whole of it covers, whether it
    /// goes on past that, and how solid it is.
    Picture { tex: &'a Texture<'static>, at: [f32; 4], tile: bool, alpha: f32 },
}

/// A shape about to be drawn: what, with what, and where. `out` is from the
/// units of the drawing to pixels.
pub(crate) struct Stamp<'a> {
    pub form: Form<'a>,
    pub fill: Fill<'a>,
    pub out: Affine,
    pub alpha: f32,
}

/// How a layer goes back on what is under it.
#[derive(Clone, Debug)]
pub(crate) struct Back {
    pub opacity: f32,
    pub blend: Blend,
    /// In pixels, the width of the curve.
    pub blur: f32,
    pub colours: Option<[f32; 20]>,
    pub turn: Affine,
    /// Not drawn at all: what is under it is as solid as this is.
    pub mask: bool,
    /// Where its numbers are: [`WindowCanvas::pop`] fills it in.
    pub rec: u32,
}

impl Default for Back {
    fn default() -> Self {
        Back { opacity: 1.0, blend: Blend::Normal, blur: 0.0, colours: None, turn: Affine::ID, mask: false, rec: 0 }
    }
}

/// An author's shader filling a box: which one, and the numbers it is given.
pub(crate) struct Program {
    pub id: u64,
    pub uniforms: Vec<f32>,
}

/// A matrix as `put` in `shapes.metal` wants it: four rows of four, and what is
/// added.
fn rows(m: &[f32; 20]) -> [[f32; 4]; 5] {
    let row = |r: usize| [m[r * 5], m[r * 5 + 1], m[r * 5 + 2], m[r * 5 + 3]];
    [row(0), row(1), row(2), row(3), [m[4], m[9], m[14], m[19]]]
}

pub(super) const PLAINLY: [f32; 20] = {
    let mut m = [0.0; 20];
    m[0] = 1.0;
    m[6] = 1.0;
    m[12] = 1.0;
    m[18] = 1.0;
    m
};

fn multiplied(c: Rgba) -> [f32; 4] {
    [c[0] * c[3], c[1] * c[3], c[2] * c[3], c[3]]
}

fn middle([x, y, w, h]: [f32; 4]) -> [f32; 4] {
    [x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0]
}

fn grown([x, y, w, h]: [f32; 4], by: f32) -> [f32; 4] {
    [x - by, y - by, w + 2.0 * by, h + 2.0 * by]
}

/// From the square of side 1 to a box.
fn onto([x, y, w, h]: [f32; 4]) -> Affine {
    Affine([w, 0.0, 0.0, h, x, y])
}

fn spread_of(s: Spread) -> f32 {
    match s {
        Spread::Pad => 0.0,
        Spread::Repeat => 1.0,
        Spread::Reflect => 2.0,
    }
}

/// How large the squares of a dithered gradient are in the drawing's units, and less
/// than nothing for a printed one's dots. A whole number of pixels at the size it is
/// drawn, or some squares would be larger than others.
fn cell_of(print: Print, scale: f32) -> f32 {
    let whole = |f: F| (f.0 * scale).round().max(1.0) / scale.max(1e-6);
    match print {
        Print::Smooth => 0.0,
        Print::Dither(f) => whole(f),
        Print::Halftone(f) => -whole(f),
    }
}

/// A gradient's two rows of geometry, on the box `[x, y, w, h]`.
fn gradient(paint: &Paint, [x, y, w, h]: [f32; 4]) -> Option<(f32, [f32; 4], f32, &[Stop], Print)> {
    match paint {
        Paint::Linear { angle, line, stops, spread, print } => {
            let (from, to) = match line {
                Some([a, b]) => ((x + w * a[0].v(), y + h * a[1].v()), (x + w * b[0].v(), y + h * b[1].v())),
                None => {
                    let (s, c) = angle.v().to_radians().sin_cos();
                    // As far each way as puts the first and the last colour on the
                    // corners that angle points at.
                    let far = ((w * s).abs() + (h * c).abs()) / 2.0;
                    let (mx, my) = (x + w / 2.0, y + h / 2.0);
                    ((mx - s * far, my + c * far), (mx + s * far, my - c * far))
                }
            };
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let long = (dx * dx + dy * dy).max(1e-12);
            Some((1.0, [dx / long, dy / long, -(from.0 * dx + from.1 * dy) / long, 0.0], spread_of(*spread), stops, *print))
        }
        Paint::Radial { at, radius, fit, stops, spread, print } => {
            let (cx, cy) = (w * at[0].v(), h * at[1].v());
            let (dx, dy) = (cx.max(w - cx), cy.max(h - cy));
            let (rx, ry) = match fit {
                true => (dx * std::f32::consts::SQRT_2, dy * std::f32::consts::SQRT_2),
                false => (dx.hypot(dy), dx.hypot(dy)),
            };
            let k = radius.v().max(1e-6);
            Some((2.0, [x + cx, y + cy, 1.0 / (rx * k).max(1e-6), 1.0 / (ry * k).max(1e-6)], spread_of(*spread), stops, *print))
        }
        Paint::Conic { at, from, stops, spread, print } => {
            Some((3.0, [x + w * at[0].v(), y + h * at[1].v(), from.v() / 360.0, 0.0], spread_of(*spread), stops, *print))
        }
        _ => None,
    }
}

/// Layers, and things seen through glass, in one frame.
///
/// ponytail: what is past them is drawn without its blur, its fade or its turn. Every one
/// is a change of what the card draws on, and with each of those SDL takes buffers as
/// large as the largest it ever needed, which it keeps: 4 MB for a blurred shape beside a
/// page of text, and several hundred of them the memory of the machine. The way out is to
/// keep a blurred picture from one frame to the next.
pub(super) const MOST_LAYERS: u32 = 64;

impl List {
    /// Take the layer that began at `at` out again and leave what is on it, but for the
    /// `masks` of it, which would be masks of what is under it.
    pub(super) fn flatten(&mut self, at: usize, masks: &[usize]) {
        let mut depth = 0;
        let mut kept = Vec::new();
        for (i, op) in self.ops.split_off(at).into_iter().enumerate().skip(1) {
            let masking = depth > 0 || masks.contains(&(at + i));
            match op {
                Op::Push { .. } if masking => depth += 1,
                Op::Pop(..) if masking => depth -= 1,
                _ if masking => {}
                op => kept.push(op),
            }
        }
        self.ops.extend(kept);
    }
}

impl WindowCanvas {
    /// Write one shape down.
    pub(crate) fn stamp(&mut self, s: &Stamp) {
        let (list, clip) = self.list();
        list.note_clip(clip);
        if let Some((patch, tex)) = list.patch(s) {
            let tex = tex.unwrap_or_else(|| self.store.any_page());
            let (list, _) = self.list();
            let at = list.patches.len();
            list.patches.push(patch);
            match list.ops.last_mut() {
                Some(Op::Shapes { tex: t, clip: c, span }) if *t == tex && *c == clip && span.end == at => span.end += 1,
                _ => list.ops.push(Op::Shapes { tex, clip, span: at..at + 1 }),
            }
        }
    }

    /// The picture that is under `s` so far, blurred by `blur` pixels and put
    /// through `colours`, seen where `s` is. Its fill is not looked at.
    pub(crate) fn glass(&mut self, s: &Stamp, blur: f32, colours: Option<&[f32; 20]>) {
        let (list, clip) = self.list();
        list.note_clip(clip);
        list.layers += 1;
        if list.layers > MOST_LAYERS {
            return;
        }
        let Some((patch, _)) = list.patch(s) else { return };
        // A picture, all of it, once: `Fill::Picture` says the same of a texture.
        let row = &mut list.numbers[patch.rec as usize..];
        row[0][1] = 4.0;
        (row[4], row[5]) = ([0.0, 0.0, 1.0, 1.0], [0.0; 4]);
        // All that a blurred pixel is made of, which is past the edge of the shape.
        let [x, y, w, h] = Affine(patch.out).bounds([0.0, 0.0, 1.0, 1.0]);
        let more = (blur * 3.0).ceil() + 1.0;
        let area = Rect::new(
            (x - more).floor() as i32,
            (y - more).floor() as i32,
            (w + 2.0 * more).ceil().max(1.0) as u32,
            (h + 2.0 * more).ceil().max(1.0) as u32,
        );
        let matrix = colours.map(|m| list.matrix(1.0, Blend::Normal, m));
        list.note(u64::from(blur.to_bits()));
        colours.into_iter().flatten().for_each(|n| list.note(u64::from(n.to_bits())));
        list.ops.push(Op::Glass { patch, area, blur, matrix, clip });
    }

    /// Draw what follows on a picture of its own, until [`WindowCanvas::pop`], which
    /// finds out how large that has to be from what was drawn on it.
    pub(crate) fn push(&mut self) {
        let (list, _) = self.list();
        list.open.push((list.ops.len(), Vec::new()));
        list.ops.push(Op::Push { area: Rect::new(0, 0, 1, 1) });
        list.note(1);
    }

    /// Put it back on what is under it. Within the clip in force when it was pushed
    /// and is again now.
    pub(crate) fn pop(&mut self, mut back: Back) {
        let whole = self.window().size_in_pixels();
        let (list, clip) = self.list();
        let Some((at, masks)) = list.open.pop() else { return };
        list.note_clip(clip);
        let whole = Rect::new(0, 0, whole.0.max(1), whole.1.max(1));
        // A layer turned on its way back may have been drawn where nothing shows.
        let within = if back.turn == Affine::ID { clip.map_or(Some(whole), |c| c.intersection(whole)) } else { None };
        let mut area = list.covered(at + 1);
        let more = (back.blur * 3.0).ceil() as i32;
        if let (Some(a), true) = (area, more > 0) {
            area = Some(Rect::new(a.x() - more, a.y() - more, a.width() + 2 * more as u32, a.height() + 2 * more as u32));
        }
        // What a blur draws in from just outside is wanted too.
        let within = within.map(|w| Rect::new(w.x() - more, w.y() - more, w.width() + 2 * more as u32, w.height() + 2 * more as u32));
        let area = match (area, within) {
            (Some(a), Some(w)) => a.intersection(w),
            (a, None) if back.turn != Affine::ID => a,
            _ => None,
        };
        if back.mask {
            // As large as what it is a mask of, which is not known until that ends:
            // nothing of it where this is not.
            if let Some(under) = list.open.last_mut() {
                under.1.push(at);
            }
        } else {
            let Some(area) = area else {
                // Nothing on it that shows.
                return list.ops.truncate(at);
            };
            list.layers += 1;
            if list.layers > MOST_LAYERS {
                return list.flatten(at, &masks);
            }
            for i in masks.into_iter().chain([at]) {
                list.ops[i] = Op::Push { area };
            }
        }
        back.rec = list.matrix(back.opacity, back.blend, back.colours.as_ref().unwrap_or(&PLAINLY));
        for i in back.rec as usize..list.numbers.len() {
            let [a, b, c, d] = list.numbers[i].map(|n| u64::from(n.to_bits()));
            list.note(a << 32 | b);
            list.note(c << 32 | d);
        }
        for n in back.turn.0.into_iter().chain([back.blur, f32::from(u8::from(back.mask))]) {
            list.note(u64::from(n.to_bits()));
        }
        list.ops.push(Op::Pop(back, clip));
    }

    /// Everything shapes, layers and programs have drawn in this frame, as one
    /// number: they are too many numbers to be marked by hand.
    pub(crate) fn digest(&self) -> u64 {
        self.peek().digest
    }

    /// Fill a texture of [`super::TextureCreator::sheet`]'s by a shader of somebody's
    /// own, before anything drawn after this.
    ///
    /// On a texture and not on the frame, because most frames are not its: it moves
    /// twenty times a second and a hand types between them.
    pub(crate) fn run_on(&mut self, sheet: &Texture, program: Program) {
        self.list().0.ops.push(Op::Run { on: sheet.raw(), serial: sheet.serial(), size: sheet.size(), program: Box::new(program) });
    }

    /// A number that is as much of this frame as what is drawn is.
    pub(crate) fn note(&mut self, word: u64) {
        self.list().0.note(word);
    }
}

impl List {
    /// The box round everything drawn since `from` that is on the same picture.
    fn covered(&self, from: usize) -> Option<Rect> {
        let mut all: Option<Rect> = None;
        let mut take = |[x, y, w, h]: [f32; 4], clip: &super::Clip| {
            let (x0, y0) = (x.floor().max(-1e6) as i32, y.floor().max(-1e6) as i32);
            let (x1, y1) = ((x + w).ceil().min(1e6) as i32, (y + h).ceil().min(1e6) as i32);
            if x1 <= x0 || y1 <= y0 {
                return;
            }
            let r = Rect::new(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32);
            if let Some(r) = clip.map_or(Some(r), |c| r.intersection(c)) {
                all = Some(all.map_or(r, |a| a.union(r)));
            }
        };
        let rect = |r: &Rect| [r.x() as f32, r.y() as f32, r.width() as f32, r.height() as f32];
        let square = [0.0, 0.0, 1.0, 1.0];
        let mut deep: Vec<Rect> = Vec::new();
        for op in &self.ops[from..] {
            match op {
                Op::Push { area } => deep.push(*area),
                Op::Pop(back, clip) => {
                    let area = deep.pop();
                    if let (true, false, Some(a)) = (deep.is_empty(), back.mask, area) {
                        take(back.turn.bounds(rect(&a)), clip);
                    }
                }
                _ if !deep.is_empty() => {}
                Op::Clear(_) => {}
                Op::Quads { clip, span, .. } => self.quads[span.clone()].iter().for_each(|q| take(q.to, clip)),
                Op::Turned { quad, clip, .. } => {
                    let [x, y, w, h] = quad.to;
                    let r = w.hypot(h) / 2.0;
                    take([x + w / 2.0 - r, y + h / 2.0 - r, 2.0 * r, 2.0 * r], clip);
                }
                Op::Shapes { clip, span, .. } => {
                    self.patches[span.clone()].iter().for_each(|p| take(Affine(p.out).bounds(square), clip));
                }
                Op::Run { .. } | Op::Screen { .. } => {}
                Op::Glass { patch, clip, .. } => take(Affine(patch.out).bounds(square), clip),
            }
        }
        all
    }

    /// One shape in numbers, and the texture it wants.
    pub(super) fn patch(&mut self, s: &Stamp) -> Option<(Patch, Option<super::Raw>)> {
        let from = self.numbers.len();
        let made = self.write(s)?;
        let p = &made.0;
        for n in p.out.iter().chain(&p.inn).chain(&p.uv).copied().collect::<Vec<_>>() {
            self.note(u64::from(n.to_bits()));
        }
        for i in from..self.numbers.len() {
            let [a, b, c, d] = self.numbers[i].map(|n| u64::from(n.to_bits()));
            self.note(a << 32 | b);
            self.note(c << 32 | d);
        }
        Some(made)
    }

    /// Fold something that decides a pixel into what [`WindowCanvas::digest`] says.
    pub(super) fn note(&mut self, word: u64) {
        self.digest = (self.digest ^ word).wrapping_mul(0x0000_0100_0000_01b3);
    }

    fn note_clip(&mut self, clip: super::Clip) {
        let Some(c) = clip else { return self.note(2) };
        self.note(crate::pack(c.x(), c.y()));
        self.note(crate::pack(c.width() as i32, c.height() as i32));
    }

    fn write(&mut self, s: &Stamp) -> Option<(Patch, Option<super::Raw>)> {
        if s.alpha <= 0.0 {
            return None;
        }
        let [a, b, c, d, ..] = s.out.0;
        let size = s.out.size();
        if size <= 0.0 || !size.is_finite() {
            return None;
        }
        // The same both ways and square on: a circle is a circle still.
        let even = ((a * a + b * b) - (c * c + d * d)).abs() < 1e-3 * size * size && (a * c + b * d).abs() < 1e-3 * size * size;
        // A pixel more than the shape, for the edge that is half in one.
        let edge = 1.0 / if even { size } else { a.hypot(b).min(c.hypot(d)).max(1e-3) };
        let mut row = [[0.0f32; 4]; 7];
        row[0] = [0.0, 0.0, 0.0, if even { size } else { 0.0 }];
        row[1] = [0.0, 0.0, -1.0, -1.0];
        row[3] = [-FAR, 0.0, 0.0, s.alpha];
        let mut tex = None;
        // The box of the drawing that is touched, and where its pixels are.
        let (unit, out, uv) = match &s.form {
            Form::Box { at, radii, band } => {
                if at[2] <= 0.0 || at[3] <= 0.0 {
                    return None;
                }
                row[1] = middle(*at);
                row[2] = fit_radii(*radii, at[2], at[3]);
                (row[3][0], row[3][1]) = *band;
                let unit = onto(grown(*at, band.1.max(0.0) + edge));
                (unit, s.out.then_inside(unit), [0.0; 4])
            }
            Form::Shadow { over, at, radii, blur } => {
                if at[2] <= 0.0 || at[3] <= 0.0 {
                    return None;
                }
                row[0][0] = 1.0;
                if let Some((over, corners)) = over {
                    row[1] = middle(*over);
                    row[2] = fit_radii(*corners, over[2], over[3]);
                }
                row[3][2] = blur.max(0.1 * edge);
                row[5] = middle(*at);
                row[6] = fit_radii(*radii, at[2], at[3]);
                let unit = onto(grown(*at, blur * 3.0 + edge));
                (unit, s.out.then_inside(unit), [0.0; 4])
            }
            Form::Inset { at, radii, hole, hole_radii, blur } => {
                if at[2] <= 0.0 || at[3] <= 0.0 {
                    return None;
                }
                row[0][0] = 2.0;
                row[1] = middle(*at);
                row[2] = fit_radii(*radii, at[2], at[3]);
                row[3][2] = blur.max(0.1 * edge);
                row[5] = middle([hole[0], hole[1], hole[2].max(0.0), hole[3].max(0.0)]);
                row[6] = fit_radii(*hole_radii, hole[2].max(0.0), hole[3].max(0.0));
                let unit = onto(grown(*at, edge));
                (unit, s.out.then_inside(unit), [0.0; 4])
            }
            Form::Print { tex: t, at } => {
                if at[2] <= 0.0 || at[3] <= 0.0 {
                    return None;
                }
                row[0][0] = 3.0;
                tex = Some(t.raw());
                self.note(t.serial());
                (onto(*at), s.out.then_inside(onto(*at)), t.uv())
            }
            Form::Mask { tex: t, at } => {
                row[0][0] = 3.0;
                tex = Some(t.raw());
                self.note(t.serial());
                let out = onto(*at);
                (s.out.inverse()?.then_inside(out), out, t.uv())
            }
        };
        let mut patch = Patch { rec: 0, out: out.0, inn: unit.0, uv };
        patch.rec = self.numbers.len() as u32;
        match &s.fill {
            Fill::Ink(c) => row[4] = multiplied(*c),
            Fill::Picture { tex: t, at, tile, alpha } => {
                // One texture to a draw: a mask filled with a picture is a layer,
                // which is the caller's business.
                debug_assert!(tex.is_none());
                tex = Some(t.raw());
                self.note(t.serial());
                row[0][1] = 4.0;
                let part = t.uv();
                row[4] = part;
                // Half a pixel in from its edge, so that nothing of its neighbour
                // on the page is mixed in.
                let (w, h) = t.size();
                row[5] = [f32::from(*tile), 0.0, part[2] / w as f32 / 2.0, part[3] / h as f32 / 2.0];
                row[3][3] *= alpha;
                let [ux, uy] = [unit.0[4], unit.0[5]];
                patch.uv = [(ux - at[0]) / at[2], (uy - at[1]) / at[3], unit.0[0] / at[2], unit.0[3] / at[3]];
            }
            Fill::Paint(Paint::Solid(ink), _) => row[4] = multiplied(ink.v()),
            Fill::Paint(paint, frame) => {
                let (kind, geometry, spread, stops, print) = gradient(paint, *frame)?;
                if stops.is_empty() {
                    return None;
                }
                row[0][1] = kind;
                row[0][2] = stops.len() as f32;
                row[4] = geometry;
                // What is repeated is what lies between the first colour and the last.
                let (first, end) = (stops[0].at.v(), stops[stops.len() - 1].at.v());
                let span = if spread > 0.0 && end - first > 1e-4 { (first, 1.0 / (end - first)) } else { (0.0, 1.0) };
                row[5] = [spread, span.0, span.1, cell_of(print, s.out.size())];
                self.numbers.extend_from_slice(&row[..6]);
                self.numbers.extend(stops.iter().map(|s| multiplied(s.ink.v())));
                let mut last = f32::MIN;
                let places: Vec<f32> = stops
                    .iter()
                    .map(|s| {
                        last = last.max((s.at.v() - span.0) * span.1);
                        last
                    })
                    .collect();
                self.numbers.extend(places.chunks(4).map(|c| std::array::from_fn(|i| c.get(i).copied().unwrap_or(FAR))));
                return Some((patch, tex));
            }
        }
        self.numbers.extend_from_slice(&row);
        Some((patch, tex))
    }

    fn matrix(&mut self, opacity: f32, blend: Blend, m: &[f32; 20]) -> u32 {
        let rec = self.numbers.len() as u32;
        // By its place in the list of names, which the shader counts by too.
        let how = Blend::NAMES.iter().position(|n| n.1 == blend).unwrap_or(0);
        self.numbers.push([opacity, how as f32, 0.0, 0.0]);
        self.numbers.extend(rows(m));
        rec
    }
}

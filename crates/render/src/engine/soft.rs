//! `shapes.metal`, in Rust, for a machine without a graphics card and for every
//! test and headless picture. The arithmetic is the shader's, in its order, so
//! that the two make the same picture; read the comments there.
//!
//! Slower by a hundred times, and it seldom matters: a panel is a few thousand pixels
//! at its corners and its edges, and what fills a window is drawn this way only where
//! there is nothing better. The two things that are on every screen are short-cut: the
//! inside of a plain box, and a shadow ([`cast`]).

use super::shape::Back;
use super::Patch;
use std::sync::{Arc, Mutex};
use zemacs_paint::Affine;

/// A picture: blue, green, red and alpha, as SDL has them, the colours already
/// multiplied by the last.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Pixels {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 4]>,
}

type V4 = [f32; 4];

fn add(a: V4, b: V4) -> V4 {
    std::array::from_fn(|i| a[i] + b[i])
}
fn times(a: V4, k: f32) -> V4 {
    a.map(|v| v * k)
}
fn lerp(a: V4, b: V4, t: f32) -> V4 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// Red first, from 0 to 1, and back.
fn seen(p: [u8; 4]) -> V4 {
    [p[2], p[1], p[0], p[3]].map(|b| f32::from(b) * (1.0 / 255.0))
}
fn stored(c: V4) -> [u8; 4] {
    let b = |v: f32| (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    [b(c[2]), b(c[1]), b(c[0]), b(c[3])]
}

/// How many rows to a thread, or all of them where starting one costs more.
fn shares(w: usize, h: usize) -> usize {
    if w * h < 40_000 {
        return h.max(1);
    }
    let n = std::thread::available_parallelism().map_or(1, usize::from).min(8);
    h.div_ceil(n).max(1)
}

impl Pixels {
    /// The colour at (u, v), from 0 to 1, mixed from the four pixels about it.
    fn at(&self, u: f32, v: f32) -> V4 {
        let (x, y) = (u * self.w as f32 - 0.5, v * self.h as f32 - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let one = |dx: i32, dy: i32| {
            let cx = (x0 as i32 + dx).clamp(0, self.w as i32 - 1) as usize;
            let cy = (y0 as i32 + dy).clamp(0, self.h as i32 - 1) as usize;
            seen(self.px[cy * self.w + cx])
        };
        // Most are looked at pixel on pixel.
        if fx < 1e-3 && fy < 1e-3 {
            return one(0, 0);
        }
        lerp(lerp(one(0, 0), one(1, 0), fx), lerp(one(0, 1), one(1, 1), fx), fy)
    }

    /// Both ways of `blur` in the shader.
    pub(super) fn blur(&mut self, sigma: f32) {
        let most = (sigma * 3.0).ceil() as usize;
        let curve: Vec<f32> = (0..=most).map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()).collect();
        let all = curve[0] + 2.0 * curve[1..].iter().sum::<f32>();
        let curve: Vec<f32> = curve.iter().map(|c| c / all).collect();
        let (w, h) = (self.w, self.h);
        // Along the rows into a picture on its side, twice, which is there and back.
        let pass = |from: &[V4], w: usize, h: usize| {
            let mut out = vec![[0.0f32; 4]; w * h];
            let part = shares(h, w);
            std::thread::scope(|s| {
                for (i, rows) in out.chunks_mut(part * h).enumerate() {
                    let curve = &curve;
                    s.spawn(move || {
                        for (j, o) in rows.iter_mut().enumerate() {
                            let (x, y) = (i * part + j / h, j % h);
                            let row = &from[y * w..(y + 1) * w];
                            let mut sum = times(row[x], curve[0]);
                            for (d, k) in curve.iter().enumerate().skip(1) {
                                sum = add(sum, times(add(row[x.saturating_sub(d)], row[(x + d).min(w - 1)]), *k));
                            }
                            *o = sum;
                        }
                    });
                }
            });
            out
        };
        let from: Vec<V4> = self.px.iter().map(|p| seen(*p)).collect();
        let across = pass(&from, w, h);
        let down = pass(&across, h, w);
        self.px = down.into_iter().map(stored).collect();
    }

    /// Every pixel through a matrix: `put` with nothing under it.
    pub(super) fn through(&mut self, r: &[V4]) {
        for p in &mut self.px {
            *p = stored(laid(seen(*p), None, r));
        }
    }
}

fn box_(p: [f32; 2], half: [f32; 2], r: V4) -> f32 {
    let side = if p[0] > 0.0 { [r[1], r[2]] } else { [r[0], r[3]] };
    let c = if p[1] > 0.0 { side[1] } else { side[0] };
    let q = [p[0].abs() - half[0] + c, p[1].abs() - half[1] + c];
    let (ox, oy) = (q[0].max(0.0), q[1].max(0.0));
    q[0].max(q[1]).min(0.0) + (ox * ox + oy * oy).sqrt() - c
}

fn erf(x: f32) -> f32 {
    let a = x.abs();
    let t = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    let t = t * t;
    x.signum() * (1.0 - 1.0 / (t * t))
}

fn row(x: f32, y: f32, sigma: f32, half: [f32; 2], r: V4) -> f32 {
    let c = if y > 0.0 { [r[3], r[2]] } else { [r[0], r[1]] };
    let reach = c.map(|c| {
        let d = (half[1] - c - y.abs()).min(0.0);
        half[0] - c + (c * c - d * d).max(0.0).sqrt()
    });
    let k = 0.707_106_8 / sigma;
    0.5 * (erf((x + reach[0]) * k) - erf((x - reach[1]) * k))
}

fn spread(p: [f32; 2], half: [f32; 2], r: V4, sigma: f32) -> f32 {
    if p[1].abs() > half[1] + 3.0 * sigma || half[0] <= 0.0 || half[1] <= 0.0 {
        return 0.0;
    }
    let within = |v: f32| v.max(p[1] - half[1]).min(p[1] + half[1]);
    let (lo, hi) = (within(-3.0 * sigma), within(3.0 * sigma));
    let step = (hi - lo) / 6.0;
    let sum: f32 = (0..6)
        .map(|i| {
            let y = lo + step * (i as f32 + 0.5);
            row(p[0], p[1] - y, sigma, half, r) * (-(y * y) / (2.0 * sigma * sigma)).exp() * step
        })
        .sum();
    (sum * 0.398_942_28 / sigma).clamp(0.0, 1.0)
}

fn fract(v: f32) -> f32 {
    v - v.floor()
}

fn along(kind: i32, p: [f32; 2], a: V4, b: V4) -> f32 {
    let t = match kind {
        1 => p[0] * a[0] + p[1] * a[1] + a[2],
        2 => ((p[0] - a[0]) * a[2]).hypot((p[1] - a[1]) * a[3]),
        _ => fract((p[0] - a[0]).atan2(a[1] - p[1]) / std::f32::consts::TAU - a[2]),
    };
    let t = if b[0] > 0.0 { (t - b[1]) * b[2] } else { t };
    match b[0] as i32 {
        1 => fract(t),
        2 => 1.0 - (fract(t * 0.5) * 2.0 - 1.0).abs(),
        _ => t.clamp(0.0, 1.0),
    }
}

/// How much of the second of two colours there is at `p`: see the shader's.
fn printed(f: f32, p: [f32; 2], cell: f32, px: f32) -> f32 {
    if cell == 0.0 {
        return f;
    }
    if cell > 0.0 {
        const ORDER: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
        let [x, y] = p.map(|v| (v / cell + 1e-3).floor() as i32 & 3);
        return f32::from(u8::from(f > (f32::from(ORDER[(y * 4 + x) as usize]) + 0.5) / 16.0));
    }
    let k = std::f32::consts::PI * std::f32::consts::SQRT_2 / -cell;
    let high = 0.5 + 0.25 * (((p[0] + p[1]) * k).cos() + ((p[0] - p[1]) * k).cos());
    let soft = (2.2 * px / -cell).min(0.5);
    match f {
        f if f <= 0.0 => 0.0,
        f if f >= 1.0 => 1.0,
        _ => ((high - (1.0 - f)) / soft + 0.5).clamp(0.0, 1.0),
    }
}

fn stops(s: &[V4], count: usize, t: f32, p: [f32; 2], cell: f32, px: f32) -> V4 {
    let at = |i: usize| s[count + (i >> 2)][i & 3];
    if t <= at(0) {
        return s[0];
    }
    for i in 1..count {
        let hi = at(i);
        if t < hi {
            return lerp(s[i - 1], s[i], printed((t - at(i - 1)) / (hi - at(i - 1)).max(1e-6), p, cell, px));
        }
    }
    s[count - 1]
}

fn grain(x: i32, y: i32) -> f32 {
    (fract(52.982_918 * fract(x as f32 * 0.067_110_56 + y as f32 * 0.005_837_15)) - 0.5) / 255.0
}

/// How solid the shape of a record is at `p`. `step` is how far it is to the next
/// pixel across, and the next one down, for a record that says to find out.
fn cover(r: &[V4], p: [f32; 2], step: [[f32; 2]; 2], mask: impl FnOnce() -> f32) -> f32 {
    let form = r[0][0] as i32;
    if form == 3 {
        return mask() * r[3][3];
    }
    let half = [r[1][2], r[1][3]];
    let q = [p[0] - r[1][0], p[1] - r[1][1]];
    let d = box_(q, half, r[2]);
    let mut scale = r[0][3];
    if scale <= 0.0 {
        let far = |s: [f32; 2]| box_([q[0] + s[0], q[1] + s[1]], half, r[2]) - d;
        scale = 1.0 / far(step[0]).hypot(far(step[1])).max(1e-6);
    }
    let mut c = (0.5 - (d - r[3][1]) * scale).clamp(0.0, 1.0);
    let away = || spread([p[0] - r[5][0], p[1] - r[5][1]], [r[5][2], r[5][3]], r[6], r[3][2]);
    match form {
        0 => c -= (0.5 - (d - r[3][0]) * scale).clamp(0.0, 1.0),
        1 if half[0] < 0.0 => c = away(),
        1 => c = if c < 1.0 { away() * (1.0 - c) } else { 0.0 },
        _ => c = if c > 0.0 { c * (1.0 - away()) } else { 0.0 },
    }
    c * r[3][3]
}

/// Draw one shape onto `to`, whose first pixel is `at` of the frame's and which is
/// part of a picture whose first is `on`.
pub(super) fn fill(to: &mut Pixels, at: (i32, i32), on: (i32, i32), p: &Patch, numbers: &[V4], tex: Option<&Pixels>) {
    let Some(back) = Affine(p.out).inverse() else { return };
    let r = &numbers[p.rec as usize..];
    let [bx, by, bw, bh] = Affine(p.out).bounds([0.0, 0.0, 1.0, 1.0]);
    let (w, h) = (to.w as i32, to.h as i32);
    let (x0, x1) = (((bx.floor() as i32) - at.0).clamp(0, w), (((bx + bw).ceil() as i32) - at.0).clamp(0, w));
    let (y0, y1) = (((by.floor() as i32) - at.1).clamp(0, h), (((by + bh).ceil() as i32) - at.1).clamp(0, h));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let to_drawing = Affine(p.inn).then_inside(back);
    let [a, b, c, d, ..] = to_drawing.0;
    let step = [[a, b], [c, d]];
    let (form, paint, count) = (r[0][0] as i32, r[0][1] as i32, r[0][2] as usize);
    if form == 1 && paint == 0 && r[0][3] > 0.0 && b == 0.0 && c == 0.0 && a > 0.0 && d > 0.0 {
        return cast(to, at, on, (x0, x1), (y0, y1), to_drawing, r);
    }
    // The whole of a plain box but its edge is one colour, and is most of it.
    let deep = (form == 0 && paint == 0 && r[0][3] > 0.0).then(|| r[3][0] + 1.0 / r[0][3]);
    let one = |x: i32, y: i32, under: &mut [u8; 4]| {
        let (fx, fy) = ((x + at.0) as f32 + 0.5, (y + at.1) as f32 + 0.5);
        let (ux, uy) = back.apply(fx, fy);
        if !(0.0..=1.0).contains(&ux) || !(0.0..=1.0).contains(&uy) {
            return;
        }
        let (lx, ly) = to_drawing.apply(fx, fy);
        let uv = [p.uv[0] + ux * p.uv[2], p.uv[1] + uy * p.uv[3]];
        let look = |u: f32, v: f32| tex.map_or([0.0; 4], |t| t.at(u, v));
        let c = cover(r, [lx, ly], step, || look(uv[0], uv[1])[3]);
        if c <= 0.0 {
            return;
        }
        let (gx, gy) = (x + at.0 - on.0, y + at.1 - on.1);
        let out = match paint {
            0 => {
                let g = if form == 1 || form == 2 { grain(gx, gy) * r[4][3] } else { 0.0 };
                times(r[4], c).map(|v| v + g)
            }
            4 => {
                let u = if r[5][0] > 0.0 { uv.map(fract) } else { uv };
                let (m, z) = ([r[5][2], r[5][3]], r[4]);
                let t = look((z[0] + u[0] * z[2]).max(z[0] + m[0]).min(z[0] + z[2] - m[0]), (z[1] + u[1] * z[3]).max(z[1] + m[1]).min(z[1] + z[3] - m[1]));
                let t = if r[5][1] > 0.0 { t } else { [t[0] * t[3], t[1] * t[3], t[2] * t[3], t[3]] };
                times(t, c)
            }
            kind => {
                let px = 1.0 / if r[0][3] > 0.0 { r[0][3] } else { 1.0 };
                let s = stops(&r[6..], count, along(kind, [lx, ly], r[4], r[5]), [lx, ly], r[5][3], px);
                let g = if r[5][3] == 0.0 { grain(gx, gy) * s[3] * c } else { 0.0 };
                times(s, c).map(|v| v + g)
            }
        };
        let below = seen(*under);
        *under = stored(add(out, times(below, 1.0 - out[3].clamp(0.0, 1.0))));
    };
    // And a line round one has nothing in its middle, which is most of that.
    let hollow = (form == 0 && r[0][3] > 0.0).then(|| r[3][0] - 1.0 / r[0][3]);
    let work = |first: i32, rows: &mut [[u8; 4]]| {
        for (i, line) in rows.chunks_mut(w as usize).enumerate() {
            let y = first + i as i32;
            let line = &mut line[x0 as usize..x1 as usize];
            let mut i = 0;
            while i < line.len() {
                if let Some(edge) = hollow.filter(|e| *e > -r[1][2].min(r[1][3])) {
                    let (lx, ly) = to_drawing.apply((x0 + i as i32 + at.0) as f32 + 0.5, (y + at.1) as f32 + 0.5);
                    let d = box_([lx - r[1][0], ly - r[1][1]], [r[1][2], r[1][3]], r[2]);
                    if d < edge {
                        i += (((edge - d) * r[0][3]) as usize).max(1);
                        continue;
                    }
                }
                // Deep inside, skip to where it is not.
                if let Some(edge) = deep.filter(|e| *e < -1.0) {
                    let (lx, ly) = to_drawing.apply((x0 + i as i32 + at.0) as f32 + 0.5, (y + at.1) as f32 + 0.5);
                    let d = box_([lx - r[1][0], ly - r[1][1]], [r[1][2], r[1][3]], r[2]);
                    if d < -2.0 / r[0][3] && d > edge {
                        // That far from any edge is that far along the row as well.
                        let n = (((-d) * r[0][3]) as usize).min(line.len() - i).max(1);
                        let (ink, solid) = (times(r[4], r[3][3]), r[4][3] * r[3][3]);
                        for u in &mut line[i..i + n] {
                            *u = stored(if solid >= 1.0 { ink } else { add(ink, times(seen(*u), 1.0 - solid)) });
                        }
                        i += n;
                        continue;
                    }
                }
                one(x0 + i as i32, y, &mut line[i]);
                i += 1;
            }
        }
    };
    let rows = &mut to.px[y0 as usize * w as usize..y1 as usize * w as usize];
    shared_out(rows, w as usize, (x1 - x0) as usize, |first, rows| work(y0 + first as i32, rows));
}

/// `work` over the lines of `rows`, `w` to a line, from number `first` of them on: some
/// to each processor, if there are enough with `across` of each to do.
fn shared_out<T: Send>(rows: &mut [T], w: usize, across: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    let high = rows.len() / w.max(1);
    let part = shares(across, high);
    if part >= high {
        return work(0, rows);
    }
    std::thread::scope(|s| {
        for (i, rows) in rows.chunks_mut(part * w).enumerate() {
            let work = &work;
            s.spawn(move || work(i * part, rows));
        }
    });
}

/// How dark a shadow is at the places where it differs, for the last few that were drawn.
static CASTS: Mutex<Vec<(u64, Arc<[f32]>)>> = Mutex::new(Vec::new());

/// Across or down a shadow: for each pixel, which of `places` it is as dark as.
struct Side {
    like: Vec<u32>,
    places: Vec<f32>,
    half: f32,
}

impl Side {
    /// `pixels` are their places from the middle of a box `half` as long as this to
    /// each side, whose shadow is the same all along but for `ends` at each.
    fn new(pixels: impl Iterator<Item = f32>, half: f32, ends: f32) -> Side {
        let short = half.min(ends);
        let (mut like, mut places, mut middle) = (Vec::new(), Vec::new(), None);
        for v in pixels {
            let inside = half - v.abs() >= ends;
            let at = match middle.filter(|_| inside) {
                Some(at) => at,
                None => {
                    // The same place on a box no longer than its two ends.
                    places.push(if inside { 0.0 } else { v - v.signum() * (half - short) });
                    places.len() as u32 - 1
                }
            };
            if inside {
                middle = Some(at);
            }
            like.push(at);
        }
        Side { like, places, half: short }
    }
}

/// The shadow of an upright box, in one colour, which is every shadow the editor itself
/// casts. Worked out pixel by pixel as `cover` does it, one behind a palette took a sixth
/// of a second: twelve curves to each of a million pixels, for a picture that is four
/// corners and what is between them, and the same in the next frame. So those are worked
/// out once, and what is under the box that casts it is passed over.
fn cast(to: &mut Pixels, at: (i32, i32), on: (i32, i32), (x0, x1): (i32, i32), (y0, y1): (i32, i32), to_drawing: Affine, r: &[V4]) {
    let (sigma, round) = (r[3][2], r[6]);
    let ends = round.into_iter().fold(0.0, f32::max) + 3.0 * sigma;
    let place = |x: i32, y: i32| to_drawing.apply((x + at.0) as f32 + 0.5, (y + at.1) as f32 + 0.5);
    let cols = Side::new((x0..x1).map(|x| place(x, 0).0 - r[5][0]), r[5][2], ends);
    let lines = Side::new((y0..y1).map(|y| place(0, y).1 - r[5][1]), r[5][3], ends);
    let half = [cols.half, lines.half];
    let wide = cols.places.len();
    let key = {
        let all = [sigma, half[0], half[1], wide as f32].into_iter().chain(round);
        let all = all.chain(cols.places.iter().copied()).chain(lines.places.iter().copied());
        all.fold(0xcbf2_9ce4_8422_2325u64, |h, v| (h ^ u64::from(v.to_bits())).wrapping_mul(0x0100_0000_01b3).rotate_left(23))
    };
    let kept = CASTS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == key).map(|(_, dark)| dark.clone());
    let dark = kept.unwrap_or_else(|| {
        let mut dark = vec![0.0; wide * lines.places.len()];
        // Each is as much to do as a dozen of anything else that is shared out.
        shared_out(&mut dark, wide, wide * 12, |first, rows| {
            for (row, y) in rows.chunks_mut(wide).zip(&lines.places[first..]) {
                for (v, x) in row.iter_mut().zip(&cols.places) {
                    *v = spread([*x, *y], half, round, sigma);
                }
            }
        });
        let dark: Arc<[f32]> = dark.into();
        let mut casts = CASTS.lock().unwrap_or_else(|e| e.into_inner());
        if casts.len() >= 24 {
            casts.remove(0);
        }
        casts.push((key, dark.clone()));
        dark
    });
    let (w, ink, scale) = (to.w, times(r[4], r[3][3]), r[0][3]);
    let over = (r[1][2] >= 0.0).then_some([r[1][2], r[1][3]]);
    let rows = &mut to.px[y0 as usize * w..y1 as usize * w];
    shared_out(rows, w, (x1 - x0) as usize, |first, rows| {
        for (n, line) in rows.chunks_mut(w).enumerate() {
            let y = y0 + (first + n) as i32;
            let dark = &dark[lines.like[first + n] as usize * wide..][..wide];
            let line = &mut line[x0 as usize..x1 as usize];
            // How far the box that casts it is from here: nothing changes that is nearer.
            let (mut i, mut clear) = (0, 0);
            while i < line.len() {
                let mut open = 1.0;
                if let Some(half) = over.filter(|_| i >= clear) {
                    let (lx, ly) = place(x0 + i as i32, y);
                    let d = box_([lx - r[1][0], ly - r[1][1]], half, r[2]) * scale;
                    if d <= -0.5 {
                        i += ((-d - 0.5) as usize).max(1);
                        continue;
                    }
                    open = (d + 0.5).min(1.0);
                    clear = i + (d - 0.5).max(0.0) as usize;
                }
                let c = dark[cols.like[i] as usize] * open;
                // Less than half a step of a colour changes none.
                if c * ink[3] > 0.002 {
                    let g = grain(x0 + i as i32 + at.0 - on.0, y + at.1 - on.1) * r[4][3];
                    let out = times(ink, c).map(|v| v + g);
                    line[i] = stored(add(out, times(seen(line[i]), 1.0 - out[3].clamp(0.0, 1.0))));
                }
                i += 1;
            }
        }
    });
}

/// `blend` in the shader, for one colour of the three.
fn blend(how: i32, b: f32, s: f32) -> f32 {
    match how {
        1 => b * s,
        2 => b + s - b * s,
        3 if b <= 0.5 => 2.0 * b * s,
        3 => 1.0 - 2.0 * (1.0 - b) * (1.0 - s),
        4 => b.min(s),
        5 => b.max(s),
        6 if b <= 0.0 => 0.0,
        6 => (b / (1.0 - s).max(1e-5)).min(1.0),
        7 if b >= 1.0 => 1.0,
        7 => 1.0 - ((1.0 - b) / s.max(1e-5)).min(1.0),
        8 if s <= 0.5 => 2.0 * b * s,
        8 => 1.0 - 2.0 * (1.0 - b) * (1.0 - s),
        9 if s <= 0.5 => b - (1.0 - 2.0 * s) * b * (1.0 - b),
        9 => {
            let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
            b + (2.0 * s - 1.0) * (d - b)
        }
        10 => (b - s).abs(),
        11 => b + s - 2.0 * b * s,
        12 => (b + s).min(1.0),
        _ => s,
    }
}

/// `put` in the shader. `r` is its record.
fn laid(c: V4, under: Option<V4>, r: &[V4]) -> V4 {
    let k = if c[3] > 0.0 { 1.0 / c[3] } else { 0.0 };
    let u = [c[0] * k, c[1] * k, c[2] * k, c[3]];
    let dot = |a: V4| a.iter().zip(u).map(|(a, b)| a * b).sum::<f32>();
    let mut u: V4 = std::array::from_fn(|i| (dot(r[1 + i]) + r[5][i]).clamp(0.0, 1.0));
    u[3] *= r[0][0];
    let Some(b) = under else { return [u[0] * u[3], u[1] * u[3], u[2] * u[3], u[3]] };
    let how = r[0][1] as i32;
    let mut out: V4 = std::array::from_fn(|i| {
        let bc = if b[3] > 0.0 { b[i] / b[3] } else { 0.0 };
        let mixed = (1.0 - b[3]) * u[i] + b[3] * blend(how, bc, u[i]);
        mixed * u[3] + b[i] * (1.0 - u[3])
    });
    out[3] = u[3] + b[3] * (1.0 - u[3]);
    out
}

/// Put a layer back on `to`, whose first pixel is `at` of the frame's, the layer's
/// being `from`.
pub(super) fn put(to: &mut Pixels, at: (i32, i32), layer: &Pixels, from: (i32, i32), back: &Back, r: &[V4]) {
    let Some(inverse) = back.turn.inverse() else { return };
    let (lw, lh) = (layer.w as f32, layer.h as f32);
    let w = to.w;
    let turned = back.turn != Affine::ID;
    for (y, line) in to.px.chunks_mut(w).enumerate() {
        for (x, under) in line.iter_mut().enumerate() {
            let (px, py) = inverse.apply((x as i32 + at.0) as f32 + 0.5, (y as i32 + at.1) as f32 + 0.5);
            let (lx, ly) = (px - from.0 as f32, py - from.1 as f32);
            let outside = lx < 0.0 || ly < 0.0 || lx > lw || ly > lh;
            if outside && !back.mask {
                continue;
            }
            let c = match (outside, turned) {
                (true, _) => [0.0; 4],
                (_, false) => seen(layer.px[ly as usize * layer.w + lx as usize]),
                _ => layer.at(lx / lw, ly / lh),
            };
            let below = seen(*under);
            *under = stored(match back.mask {
                true => times(below, c[3]),
                false if c[3] <= 0.0 && back.colours.is_none() => continue,
                false => laid(c, Some(below), r),
            });
        }
    }
}

/// The picture as sharp between its pixels as on them: `sharp` in the shader, with the
/// sixteen looks that the card makes in nine.
fn sharp(px: &Pixels, s: [f32; 2]) -> V4 {
    let (x, y) = ((s[0] - 0.5).floor(), (s[1] - 0.5).floor());
    let weigh = |f: f32| {
        [f * (-0.5 + f * (1.0 - 0.5 * f)), 1.0 + f * f * (-2.5 + 1.5 * f), f * (0.5 + f * (2.0 - 1.5 * f)), f * f * (-0.5 + 0.5 * f)]
    };
    let (wx, wy) = (weigh(s[0] - 0.5 - x), weigh(s[1] - 0.5 - y));
    let on = |v: f32, d: usize, n: usize| (v as i32 + d as i32 - 1).clamp(0, n as i32 - 1) as usize;
    let mut sum = [0.0; 4];
    for (j, wy) in wy.iter().enumerate() {
        let row = on(y, j, px.h) * px.w;
        for (i, wx) in wx.iter().enumerate() {
            sum = add(sum, times(seen(px.px[row + on(x, i, px.w)]), wx * wy));
        }
    }
    sum.map(|v| v.clamp(0.0, 1.0))
}

/// The finished frame behind the glass of a tube: `screen` in the shader, whose light
/// falls off by `spill` pixels.
///
/// ponytail: all of the window on every frame. Of one 2200 by 1520, a debug build takes
/// 28 ms for the rows and 138 with all four dials, where a card takes one and three. So
/// it is for pictures taken without a window, to be of what the theme looks like, and a
/// window without a card goes without (`WindowCanvas::has_glass`). The way up is to do
/// the parts that changed, which the glow makes larger by as far as it reaches.
pub(super) fn screen(to: &mut Pixels, r: &[V4], spill: f32) {
    let ([scan, glow, k, dim], [w, h, period, _], page) = (r[0], r[1], r[2]);
    let lit = (glow > 0.0).then(|| {
        let (hw, hh) = (to.w.div_ceil(2), to.h.div_ceil(2));
        let mut half = Pixels { w: hw, h: hh, px: Vec::with_capacity(hw * hh) };
        for y in 0..hh {
            half.px.extend((0..hw).map(|x| stored(to.at((2 * x + 1) as f32 / w, (2 * y + 1) as f32 / h))));
        }
        half.blur(spill / 2.0);
        half
    });
    let from = Pixels { w: to.w, h: to.h, px: to.px.clone() };
    let wide = to.w;
    shared_out(&mut to.px, wide, wide, |first, rows| {
        for (i, px) in rows.iter_mut().enumerate() {
            let p = [(i % wide) as f32 + 0.5, (first + i / wide) as f32 + 0.5];
            let c = [p[0] / w * 2.0 - 1.0, p[1] / h * 2.0 - 1.0];
            let s = super::tube::bent(p, [w, h], k);
            let mut col = if k > 0.0 { sharp(&from, s) } else { seen(*px) };
            if let Some(lit) = &lit {
                let l = lit.at(s[0] / (2 * lit.w) as f32, s[1] / (2 * lit.h) as f32);
                let e = [0, 1, 2].map(|i| (l[i] - col[i].max(page[i])).max(0.0));
                let thin = 1.0 - e[0].max(e[1]).max(e[2]).min(1.0);
                (0..3).for_each(|i| col[i] += e[i] * 2.0 * glow * thin * thin);
            }
            let mut light = 1.0;
            if scan > 0.0 {
                let beam = 0.5 + 0.5 * (std::f32::consts::TAU * s[1] / period).cos();
                let deep = 0.62 * scan * (1.0 - 0.45 * (0.299 * col[0] + 0.587 * col[1] + 0.114 * col[2]));
                light *= (1.0 - deep * (1.0 - beam)) * (1.0 + 0.3 * deep);
            }
            let t = ((c[0] * c[0] + c[1] * c[1] - 0.45) / 1.55).clamp(0.0, 1.0);
            light *= 1.0 - 0.6 * dim * t * t * (3.0 - 2.0 * t);
            let edge = |s: f32, size: f32| (s.min(size - s) + 0.5).clamp(0.0, 1.0);
            light *= edge(s[0], w) * edge(s[1], h);
            let g = grain(p[0] as i32, p[1] as i32);
            let [r, g, b] = [0, 1, 2].map(|i| col[i] * light + g);
            *px = stored([r, g, b, 1.0]);
        }
    });
}

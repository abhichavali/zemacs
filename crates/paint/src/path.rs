//! Outlines: SVG's path language, the curves behind the other shapes, turning and
//! moving them, and the arithmetic an outline is asked for (how long, how large,
//! what is inside).

use crate::{Num, Point, Shape, F};

/// One stroke of the pen.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Seg {
    Move(Point),
    Line(Point),
    Quad(Point, Point),
    Cubic(Point, Point, Point),
    Close,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Path(pub Vec<Seg>);

/// `x' = a x + c y + e`, `y' = b x + d y + f`: SVG's `matrix(a b c d e f)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine(pub [f32; 6]);

impl Affine {
    pub const ID: Affine = Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn shift(x: f32, y: f32) -> Self {
        Affine([1.0, 0.0, 0.0, 1.0, x, y])
    }

    pub fn scale(s: f32) -> Self {
        Affine([s, 0.0, 0.0, s, 0.0, 0.0])
    }

    /// Clockwise, in degrees. Whole quarters come out exact, so a box turned by one
    /// has straight edges.
    pub fn turn(degrees: f32) -> Self {
        let (s, c) = match degrees.rem_euclid(360.0) {
            0.0 => (0.0, 1.0),
            90.0 => (1.0, 0.0),
            180.0 => (0.0, -1.0),
            270.0 => (-1.0, 0.0),
            d => d.to_radians().sin_cos(),
        };
        Affine([c, s, -s, c, 0.0, 0.0])
    }

    /// First `inner`, then this.
    pub fn then_inside(self, inner: Affine) -> Self {
        let ([a, b, c, d, e, f], [g, h, i, j, k, l]) = (self.0, inner.0);
        Affine([a * g + c * h, b * g + d * h, a * i + c * j, b * i + d * j, a * k + c * l + e, b * k + d * l + f])
    }

    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }

    /// The way back, or `None` from something flat.
    pub fn inverse(&self) -> Option<Self> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if det.abs() < 1e-9 || !det.is_finite() {
            return None;
        }
        let (a, b, c, d) = (d / det, -b / det, -c / det, a / det);
        Some(Affine([a, b, c, d, -(a * e + c * f), -(b * e + d * f)]))
    }

    /// How much larger it makes things, on the whole.
    pub fn size(&self) -> f32 {
        let [a, b, c, d, ..] = self.0;
        (a * d - b * c).abs().sqrt()
    }

    /// Nothing but moved and made larger by the same both ways, so that a straight
    /// edge is one still, and a circle.
    pub fn upright(&self) -> bool {
        let [a, b, c, d, ..] = self.0;
        b == 0.0 && c == 0.0 && a > 0.0 && (a - d).abs() < 1e-5 * a
    }

    /// The box round a box once it has been through this, as `[x, y, w, h]`.
    pub fn bounds(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        let mut b = Bounds::default();
        for (px, py) in [(x, y), (x + w, y), (x, y + h), (x + w, y + h)] {
            let (px, py) = self.apply(px, py);
            b.take(px, py);
        }
        b.rect()
    }
}

#[derive(Clone, Copy)]
struct Bounds([f32; 4]);

impl Default for Bounds {
    fn default() -> Self {
        Bounds([f32::MAX, f32::MAX, f32::MIN, f32::MIN])
    }
}

impl Bounds {
    fn take(&mut self, x: f32, y: f32) {
        let b = &mut self.0;
        *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
    fn rect(&self) -> [f32; 4] {
        let b = self.0;
        if b[0] > b[2] { [0.0; 4] } else { [b[0], b[1], b[2] - b[0], b[3] - b[1]] }
    }
}

/// An outline as straight lines, each a run of points that is closed or is not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flat(pub Vec<(Vec<(f32, f32)>, bool)>);

/// How much of a quarter turn a cubic's handles are of its radius.
const ROUND: f32 = 0.552_284_8;

impl Path {
    pub(crate) fn numbers(&mut self, each: &mut dyn FnMut(&mut Num)) {
        for s in &mut self.0 {
            match s {
                Seg::Move(p) | Seg::Line(p) => p.iter_mut().for_each(&mut *each),
                Seg::Quad(a, b) => a.iter_mut().chain(b).for_each(&mut *each),
                Seg::Cubic(a, b, c) => a.iter_mut().chain(b).chain(c).for_each(&mut *each),
                Seg::Close => {}
            }
        }
    }

    /// The outline of any shape.
    pub fn of(shape: &Shape) -> Path {
        let mut p = Path::default();
        match shape {
            Shape::Path(path) => return path.clone(),
            Shape::Rect { x, y, w, h, radii } => {
                let (x, y, w, h) = (x.v(), y.v(), w.v().max(0.0), h.v().max(0.0));
                p.rounded([x, y, w, h], fit_radii(radii.each_ref().map(Num::v), w, h));
            }
            Shape::Ellipse { cx, cy, rx, ry } => {
                p.arc([cx.v(), cy.v()], [rx.v(), ry.v()], 0.0, 360.0, true);
                p.0.push(Seg::Close);
            }
            Shape::Arc { cx, cy, rx, ry, from, sweep, pie } => {
                let (at, sweep) = ([cx.v(), cy.v()], sweep.v().clamp(-360.0, 360.0));
                if *pie {
                    p.to(Seg::Move, at[0], at[1]);
                }
                p.arc(at, [rx.v(), ry.v()], from.v(), sweep, !pie);
                if *pie {
                    p.0.push(Seg::Close);
                }
            }
            Shape::Line { points, closed, smooth } => {
                let at: Vec<(f32, f32)> = points.iter().map(|p| (p[0].v(), p[1].v())).collect();
                if *smooth && at.len() > 2 {
                    p.through(&at, *closed);
                } else {
                    for (i, (x, y)) in at.iter().enumerate() {
                        p.to(if i == 0 { Seg::Move } else { Seg::Line }, *x, *y);
                    }
                }
                if *closed {
                    p.0.push(Seg::Close);
                }
            }
        }
        p
    }

    fn to(&mut self, how: fn(Point) -> Seg, x: f32, y: f32) {
        self.0.push(how([x.into(), y.into()]));
    }

    fn curve(&mut self, a: (f32, f32), b: (f32, f32), c: (f32, f32)) {
        let p = |(x, y): (f32, f32)| [x.into(), y.into()];
        self.0.push(Seg::Cubic(p(a), p(b), p(c)));
    }

    fn rounded(&mut self, [x, y, w, h]: [f32; 4], [tl, tr, br, bl]: [f32; 4]) {
        let k = 1.0 - ROUND;
        self.to(Seg::Move, x + tl, y);
        self.to(Seg::Line, x + w - tr, y);
        if tr > 0.0 {
            self.curve((x + w - tr * k, y), (x + w, y + tr * k), (x + w, y + tr));
        }
        self.to(Seg::Line, x + w, y + h - br);
        if br > 0.0 {
            self.curve((x + w, y + h - br * k), (x + w - br * k, y + h), (x + w - br, y + h));
        }
        self.to(Seg::Line, x + bl, y + h);
        if bl > 0.0 {
            self.curve((x + bl * k, y + h), (x, y + h - bl * k), (x, y + h - bl));
        }
        self.to(Seg::Line, x, y + tl);
        if tl > 0.0 {
            self.curve((x, y + tl * k), (x + tl * k, y), (x + tl, y));
        }
        self.0.push(Seg::Close);
    }

    /// Round an ellipse, clockwise from the top, in pieces of a quarter at most.
    fn arc(&mut self, [cx, cy]: [f32; 2], [rx, ry]: [f32; 2], from: f32, sweep: f32, fresh: bool) {
        let at = |a: f32| (cx + rx * a.sin(), cy - ry * a.cos());
        let n = (sweep.abs() / 90.0).ceil().max(1.0) as usize;
        let step = (sweep / n as f32).to_radians();
        let handle = 4.0 / 3.0 * (step / 4.0).tan();
        let mut a = from.to_radians();
        let (x, y) = at(a);
        self.to(if fresh { Seg::Move } else { Seg::Line }, x, y);
        for _ in 0..n {
            let b = a + step;
            let ((x0, y0), (x1, y1)) = (at(a), at(b));
            self.curve(
                (x0 + rx * a.cos() * handle, y0 + ry * a.sin() * handle),
                (x1 - rx * b.cos() * handle, y1 - ry * b.sin() * handle),
                (x1, y1),
            );
            a = b;
        }
    }

    /// A smooth curve through points that never goes higher than the highest of
    /// two neighbours or lower than the lowest, so that a chart does not show a
    /// value nobody measured: a monotone curve where the points go one way across,
    /// and Catmull and Rom's elsewhere.
    fn through(&mut self, at: &[(f32, f32)], closed: bool) {
        let n = at.len();
        self.to(Seg::Move, at[0].0, at[0].1);
        if !closed && at.windows(2).all(|w| w[1].0 > w[0].0) {
            let slope = |i: usize| (at[i + 1].1 - at[i].1) / (at[i + 1].0 - at[i].0);
            let tangent = |i: usize| -> f32 {
                if i == 0 {
                    return slope(0);
                }
                if i == n - 1 {
                    return slope(n - 2);
                }
                let (a, b) = (slope(i - 1), slope(i));
                if a * b <= 0.0 { 0.0 } else { 2.0 * a * b / (a + b) }
            };
            for i in 0..n - 1 {
                let ((x0, y0), (x1, y1)) = (at[i], at[i + 1]);
                let third = (x1 - x0) / 3.0;
                self.curve((x0 + third, y0 + tangent(i) * third), (x1 - third, y1 - tangent(i + 1) * third), (x1, y1));
            }
            return;
        }
        let point = |i: isize| match closed {
            true => at[i.rem_euclid(n as isize) as usize],
            false => at[i.clamp(0, n as isize - 1) as usize],
        };
        for i in 0..if closed { n } else { n - 1 } as isize {
            let (a, b, c, d) = (point(i - 1), point(i), point(i + 1), point(i + 2));
            self.curve(
                (b.0 + (c.0 - a.0) / 6.0, b.1 + (c.1 - a.1) / 6.0),
                (c.0 - (d.0 - b.0) / 6.0, c.1 - (d.1 - b.1) / 6.0),
                c,
            );
        }
    }

    /// The path an SVG's `d` says, or the character it stops making sense at.
    pub fn parse(d: &str) -> Result<Path, usize> {
        let mut r = Pen { d: d.as_bytes(), i: 0 };
        let mut p = Path::default();
        let (mut x, mut y) = (0.0f32, 0.0f32);
        let (mut sx, mut sy) = (0.0, 0.0);
        // The handle the last curve ended on, for the ones that carry on from it.
        let mut last: Option<(char, f32, f32)> = None;
        let mut cmd: Option<u8> = None;
        loop {
            r.space();
            let Some(c) = r.d.get(r.i).copied() else { return Ok(p) };
            let c = if c.is_ascii_alphabetic() {
                r.i += 1;
                c
            } else {
                // Another of the last, except that a move goes on as lines.
                match cmd {
                    Some(b'M') => b'L',
                    Some(b'm') => b'l',
                    Some(b'Z' | b'z') | None => return Err(r.i),
                    Some(c) => c,
                }
            };
            cmd = Some(c);
            let (bx, by) = if c.is_ascii_lowercase() { (x, y) } else { (0.0, 0.0) };
            let mirror = |kind: char, x: f32, y: f32| match last {
                Some((k, hx, hy)) if k == kind => (2.0 * x - hx, 2.0 * y - hy),
                _ => (x, y),
            };
            let mut handle = None;
            match c.to_ascii_uppercase() {
                b'M' => {
                    (x, y) = (bx + r.number()?, by + r.number()?);
                    (sx, sy) = (x, y);
                    p.to(Seg::Move, x, y);
                }
                b'L' => {
                    (x, y) = (bx + r.number()?, by + r.number()?);
                    p.to(Seg::Line, x, y);
                }
                b'H' => {
                    x = bx + r.number()?;
                    p.to(Seg::Line, x, y);
                }
                b'V' => {
                    y = by + r.number()?;
                    p.to(Seg::Line, x, y);
                }
                b'C' | b'S' => {
                    let a = match c.to_ascii_uppercase() {
                        b'C' => (bx + r.number()?, by + r.number()?),
                        _ => mirror('c', x, y),
                    };
                    let b = (bx + r.number()?, by + r.number()?);
                    (x, y) = (bx + r.number()?, by + r.number()?);
                    p.curve(a, b, (x, y));
                    handle = Some(('c', b.0, b.1));
                }
                b'Q' | b'T' => {
                    let a = match c.to_ascii_uppercase() {
                        b'Q' => (bx + r.number()?, by + r.number()?),
                        _ => mirror('q', x, y),
                    };
                    (x, y) = (bx + r.number()?, by + r.number()?);
                    p.0.push(Seg::Quad([a.0.into(), a.1.into()], [x.into(), y.into()]));
                    handle = Some(('q', a.0, a.1));
                }
                b'A' => {
                    let (rx, ry, tilt) = (r.number()?, r.number()?, r.number()?);
                    let (large, sweep) = (r.flag()?, r.flag()?);
                    let to = (bx + r.number()?, by + r.number()?);
                    p.svg_arc((x, y), (rx.abs(), ry.abs()), tilt, large, sweep, to);
                    (x, y) = to;
                }
                b'Z' => {
                    p.0.push(Seg::Close);
                    (x, y) = (sx, sy);
                }
                _ => return Err(r.i - 1),
            }
            last = handle;
        }
    }

    /// SVG's arc from one point to another, by the notes of its specification.
    fn svg_arc(&mut self, (x0, y0): (f32, f32), (rx, ry): (f32, f32), tilt: f32, large: bool, sweep: bool, (x1, y1): (f32, f32)) {
        if rx == 0.0 || ry == 0.0 || (x0, y0) == (x1, y1) {
            return self.to(Seg::Line, x1, y1);
        }
        let (sin, cos) = tilt.to_radians().sin_cos();
        let (dx, dy) = ((x0 - x1) / 2.0, (y0 - y1) / 2.0);
        let (px, py) = (cos * dx + sin * dy, -sin * dx + cos * dy);
        // Radii that do not reach are made to.
        let short = ((px / rx).powi(2) + (py / ry).powi(2)).sqrt().max(1.0);
        let (rx, ry) = (rx * short, ry * short);
        let (a, b) = ((rx * py).powi(2) + (ry * px).powi(2), (rx * ry).powi(2));
        let k = ((b - a).max(0.0) / a).sqrt() * if large == sweep { -1.0 } else { 1.0 };
        let (cx, cy) = (k * rx * py / ry, -k * ry * px / rx);
        let from = ((py - cy) / ry).atan2((px - cx) / rx);
        let to = ((-py - cy) / ry).atan2((-px - cx) / rx);
        let mut turn = to - from;
        let round = std::f32::consts::TAU;
        if sweep && turn < 0.0 {
            turn += round;
        } else if !sweep && turn > 0.0 {
            turn -= round;
        }
        let place = |x: f32, y: f32| {
            (cos * (cx + rx * x) - sin * (cy + ry * y) + (x0 + x1) / 2.0, sin * (cx + rx * x) + cos * (cy + ry * y) + (y0 + y1) / 2.0)
        };
        let n = (turn.abs() / (round / 4.0)).ceil().max(1.0) as usize;
        let step = turn / n as f32;
        let h = 4.0 / 3.0 * (step / 4.0).tan();
        for i in 0..n {
            let (a, b) = (from + step * i as f32, from + step * (i + 1) as f32);
            let end = if i + 1 == n { (x1, y1) } else { place(b.cos(), b.sin()) };
            self.curve(place(a.cos() - h * a.sin(), a.sin() + h * a.cos()), place(b.cos() + h * b.sin(), b.sin() - h * b.cos()), end);
        }
    }

    /// As straight lines nowhere more than `off` from the curve.
    pub fn flatten(&self, off: f32) -> Flat {
        let mut out: Vec<(Vec<(f32, f32)>, bool)> = Vec::new();
        let mut at = (0.0, 0.0);
        let mut start = at;
        let p = |q: &Point| (q[0].v(), q[1].v());
        for s in &self.0 {
            // A line after a close sets out from where that one began.
            if !matches!(s, Seg::Move(_) | Seg::Close) && out.last().is_none_or(|l| l.1) {
                out.push((vec![at], false));
            }
            let line = out.last_mut().map(|l| &mut l.0);
            match (s, line) {
                (Seg::Move(q), _) => {
                    at = p(q);
                    start = at;
                    out.push((vec![at], false));
                }
                (Seg::Line(q), Some(line)) => {
                    at = p(q);
                    line.push(at);
                }
                (Seg::Quad(a, b), Some(line)) => {
                    let (a, b) = (p(a), p(b));
                    let third = |q: (f32, f32)| (q.0 + (a.0 - q.0) * 2.0 / 3.0, q.1 + (a.1 - q.1) * 2.0 / 3.0);
                    bend(line, at, third(at), third(b), b, off);
                    at = b;
                }
                (Seg::Cubic(a, b, c), Some(line)) => {
                    bend(line, at, p(a), p(b), p(c), off);
                    at = p(c);
                }
                (Seg::Close, _) => {
                    if let Some(l) = out.last_mut() {
                        l.1 = true;
                    }
                    at = start;
                }
                _ => {}
            }
        }
        Flat(out)
    }
}

/// The points of a cubic after its first, enough that no chord is `off` from it.
fn bend(out: &mut Vec<(f32, f32)>, a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32), off: f32) {
    let far = |p: (f32, f32), q: (f32, f32), r: (f32, f32)| (p.0 - 2.0 * q.0 + r.0).hypot(p.1 - 2.0 * q.1 + r.1);
    let n = (0.75 * far(a, b, c).max(far(b, c, d)) / off.max(1e-3)).sqrt().ceil().clamp(1.0, 64.0) as usize;
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        let (k0, k1, k2, k3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        out.push((k0 * a.0 + k1 * b.0 + k2 * c.0 + k3 * d.0, k0 * a.1 + k1 * b.1 + k2 * c.1 + k3 * d.1));
    }
}

impl Flat {
    /// Every line of it, the one that closes it included when `filled` or when it
    /// is closed.
    fn lines(&self, filled: bool) -> impl Iterator<Item = ((f32, f32), (f32, f32))> + '_ {
        self.0.iter().flat_map(move |(pts, closed)| {
            let back = (filled || *closed).then(|| pts.last().copied().zip(pts.first().copied())).flatten();
            pts.windows(2).map(|w| (w[0], w[1])).chain(back)
        })
    }

    pub fn length(&self) -> f32 {
        self.lines(false).map(|(a, b)| (b.0 - a.0).hypot(b.1 - a.1)).sum()
    }

    pub fn bounds(&self) -> [f32; 4] {
        let mut b = Bounds::default();
        self.0.iter().flat_map(|l| &l.0).for_each(|(x, y)| b.take(*x, *y));
        b.rect()
    }

    /// Whether a point is inside, by how many times the outline goes round it.
    pub fn holds(&self, x: f32, y: f32) -> bool {
        let mut round = 0;
        for ((x0, y0), (x1, y1)) in self.lines(true) {
            let side = (x1 - x0) * (y - y0) - (x - x0) * (y1 - y0);
            if y0 <= y && y1 > y && side > 0.0 {
                round += 1;
            } else if y0 > y && y1 <= y && side < 0.0 {
                round -= 1;
            }
        }
        round != 0
    }

    /// How far a point is from the nearest of its lines.
    pub fn far(&self, x: f32, y: f32) -> f32 {
        self.lines(false).fold(f32::MAX, |best, ((x0, y0), (x1, y1))| {
            let (dx, dy) = (x1 - x0, y1 - y0);
            let long = dx * dx + dy * dy;
            let t = if long > 0.0 { (((x - x0) * dx + (y - y0) * dy) / long).clamp(0.0, 1.0) } else { 0.0 };
            best.min((x - x0 - t * dx).hypot(y - y0 - t * dy))
        })
    }
}

/// Corners made to fit their box: all of them smaller by as much as the worst two
/// that share an edge are too large for it, as CSS has it.
pub fn fit_radii(r: [f32; 4], w: f32, h: f32) -> [f32; 4] {
    let r = r.map(|n| n.max(0.0));
    let k = [(w, r[0] + r[1]), (h, r[1] + r[2]), (w, r[2] + r[3]), (h, r[3] + r[0])]
        .into_iter()
        .filter(|(_, need)| *need > 0.0)
        .fold(1.0f32, |k, (room, need)| k.min(room.max(0.0) / need));
    r.map(|n| n * k)
}

impl Shape {
    /// The box round it, `[x, y, w, h]`, without its outline's width.
    pub fn bounds(&self) -> [f32; 4] {
        match self {
            Shape::Rect { x, y, w, h, .. } => [x.v(), y.v(), w.v().max(0.0), h.v().max(0.0)],
            Shape::Ellipse { cx, cy, rx, ry } => [cx.v() - rx.v(), cy.v() - ry.v(), rx.v() * 2.0, ry.v() * 2.0],
            other => {
                let p = Path::of(other);
                let rough = p.flatten(1.0).bounds();
                p.flatten((rough[2].max(rough[3]) / 400.0).max(1e-3)).bounds()
            }
        }
    }

    /// Whether the pointer at (x, y) is on it: inside, or within `reach` of its
    /// line for one that has no inside.
    pub fn hit(&self, x: f32, y: f32, reach: f32, filled: bool) -> bool {
        let flat = Path::of(self).flatten(0.25);
        (filled && flat.holds(x, y)) || (reach > 0.0 && flat.far(x, y) <= reach)
    }
}

/// A reader of the numbers of a path, which SVG lets run into each other.
struct Pen<'a> {
    d: &'a [u8],
    i: usize,
}

impl Pen<'_> {
    fn space(&mut self) {
        while self.d.get(self.i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            self.i += 1;
        }
    }

    fn number(&mut self) -> Result<f32, usize> {
        self.space();
        let from = self.i;
        let (mut dot, mut exp) = (false, false);
        while let Some(&c) = self.d.get(self.i) {
            let fresh = self.i == from || matches!(self.d[self.i - 1], b'e' | b'E');
            match c {
                b'0'..=b'9' => {}
                b'-' | b'+' if fresh => {}
                b'.' if !dot && !exp => dot = true,
                b'e' | b'E' if !exp && self.i > from => exp = true,
                _ => break,
            }
            self.i += 1;
        }
        std::str::from_utf8(&self.d[from..self.i]).ok().and_then(|s| s.parse().ok()).filter(|n: &f32| n.is_finite()).ok_or(from)
    }

    /// One digit, which may touch what is after it: `a1 1 0 01.5.5`.
    fn flag(&mut self) -> Result<bool, usize> {
        self.space();
        self.i += 1;
        match self.d.get(self.i - 1) {
            Some(b'0') => Ok(false),
            Some(b'1') => Ok(true),
            _ => Err(self.i - 1),
        }
    }
}

impl From<(f32, f32)> for Seg {
    fn from((x, y): (f32, f32)) -> Self {
        Seg::Line([Num::Is(F(x)), Num::Is(F(y))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(d: &str) -> Flat {
        Path::parse(d).unwrap_or_else(|at| panic!("{d}: stopped at {at}")).flatten(0.01)
    }

    fn near(a: f32, b: f32, by: f32) -> bool {
        (a - b).abs() <= by
    }

    #[test]
    fn a_path_is_read_as_svg_writes_it() {
        // A square, four ways, one of them as tightly as a minifier leaves it.
        for d in ["M0 0L10 0L10 10L0 10Z", "m0,0 10,0 0,10 -10,0z", "M0 0H10V10H0Z", "M0 0h10v10h-10z"] {
            let f = flat(d);
            assert_eq!(f.bounds(), [0.0, 0.0, 10.0, 10.0], "{d}");
            assert_eq!(f.length(), 40.0, "{d}");
        }
        // Numbers that run together, and an arc's flags that do.
        assert_eq!(flat("M.5.5L1.5-.5").0[0].0, [(0.5, 0.5), (1.5, -0.5)]);
        assert_eq!(flat("M0 0a5 5 0 0110 0"), flat("M 0 0 a 5 5 0 0 1 10 0"));
        assert_eq!(flat("M1e1 0L2E1 0").bounds(), [10.0, 0.0, 10.0, 0.0]);
    }

    #[test]
    fn a_path_that_is_not_one_says_where() {
        for (d, at) in [("L", 1), ("M0 0 K", 5), ("0 0", 0), ("M0", 2), ("M0 0Z 5 5", 6)] {
            assert_eq!(Path::parse(d), Err(at), "{d}");
        }
        assert_eq!(Path::parse("  "), Ok(Path::default()));
    }

    #[test]
    fn an_arc_is_a_circle_and_curves_carry_on_from_each_other() {
        let half = flat("M-5 0A5 5 0 0 1 5 0");
        assert!(near(half.length(), 5.0 * std::f32::consts::PI, 0.02));
        assert!(half.0[0].0.iter().all(|(x, y)| near(x.hypot(*y), 5.0, 0.01) && *y <= 0.001), "over the top");
        let below = flat("M-5 0A5 5 0 0 0 5 0");
        assert!(below.bounds()[1] >= -0.001, "and the other way under it");
        // `S` and `T` mirror the handle before them.
        assert_eq!(flat("M0 0C0 5 5 5 5 0S10 -5 10 0"), flat("M0 0C0 5 5 5 5 0C5 -5 10 -5 10 0"));
        assert_eq!(flat("M0 0Q5 5 10 0T20 0"), flat("M0 0Q5 5 10 0Q15 -5 20 0"));
    }

    #[test]
    fn a_shape_knows_what_is_inside_it() {
        let ring = Shape::Path(Path::parse("M0 0H30V30H0ZM10 10V20H20V10Z").unwrap());
        assert!(ring.hit(5.0, 5.0, 0.0, true));
        assert!(!ring.hit(15.0, 15.0, 0.0, true), "the hole of one is not");
        let circle = Shape::Ellipse { cx: 0.into(), cy: 0.into(), rx: 10.into(), ry: 10.into() };
        assert!(circle.hit(7.0, 7.0, 0.0, true) && !circle.hit(8.0, 8.0, 0.0, true));
        assert_eq!(circle.bounds(), [-10.0, -10.0, 20.0, 20.0]);
        let line = Shape::Line { points: vec![[0.into(), 0.into()], [10.into(), 0.into()]], closed: false, smooth: false };
        assert!(line.hit(5.0, 2.0, 3.0, false) && !line.hit(5.0, 4.0, 3.0, false));
    }

    #[test]
    fn a_quarter_of_a_pie_is_at_the_top_right() {
        let pie = Shape::Arc { cx: 0.into(), cy: 0.into(), rx: 10.into(), ry: 10.into(), from: 0.into(), sweep: 90.into(), pie: true };
        assert!(pie.hit(3.0, -3.0, 0.0, true));
        for (x, y) in [(-3.0, -3.0), (3.0, 3.0), (-3.0, 3.0), (8.0, -8.0)] {
            assert!(!pie.hit(x, y, 0.0, true), "{x} {y}");
        }
    }

    #[test]
    fn a_smooth_line_shows_no_value_that_was_not_there() {
        let at = [(0.0, 0.0), (10.0, 0.0), (20.0, 9.0), (30.0, 9.0), (40.0, 3.0)];
        let points = at.iter().map(|&(x, y): &(f32, f32)| [x.into(), y.into()]).collect();
        let b = Shape::Line { points, closed: false, smooth: true }.bounds();
        assert!(b[1] >= -1e-3 && b[1] + b[3] <= 9.001, "{b:?}");
    }

    #[test]
    fn corners_that_do_not_fit_are_made_to_all_alike() {
        assert_eq!(fit_radii([20.0; 4], 20.0, 40.0), [10.0; 4]);
        assert_eq!(fit_radii([30.0, 10.0, 0.0, 0.0], 20.0, 100.0), [15.0, 5.0, 0.0, 0.0]);
        assert_eq!(fit_radii([4.0; 4], 100.0, 100.0), [4.0; 4]);
    }

    #[test]
    fn there_and_back_is_where_it_was() {
        let a = Affine::shift(3.0, 4.0).then_inside(Affine::turn(30.0)).then_inside(Affine::scale(2.0));
        let (x, y) = a.apply(5.0, 6.0);
        let (x, y) = a.inverse().unwrap().apply(x, y);
        assert!(near(x, 5.0, 1e-4) && near(y, 6.0, 1e-4));
        assert!(near(a.size(), 2.0, 1e-5));
        assert!(!a.upright() && Affine::scale(2.0).upright());
        assert_eq!(Affine([0.0; 6]).inverse(), None);
    }
}

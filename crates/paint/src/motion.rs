//! Values that move: a list of places to have got to by certain times, and the
//! change of a whole drawing from what it was to what it now is.
//!
//! All of it is a function of the time since something began, asked once a frame
//! and never told anything. So nothing here has to be started or stopped, a frame
//! that was late shows the right place and not the next one, and a drawing at
//! rest costs the one comparison that finds it so.

use crate::{mix, Ink, Num, Parts, Rgba, F};
use std::collections::HashMap;

/// How something gets from one place to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Ease {
    Linear,
    /// CSS's `ease`, the default there and here.
    #[default]
    Ease,
    In,
    Out,
    InOut,
    /// A curve by its two handles, `x1 y1 x2 y2`, as CSS's `cubic-bezier`.
    Bezier([F; 4]),
    /// A weight on a spring, let go: how stiff it is, and how much it is held back.
    /// It arrives when its time is up whatever the two say, since a spring by
    /// itself never quite does.
    Spring { stiffness: F, damping: F },
    /// In so many jumps.
    Steps(u16),
}

impl Ease {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "linear" => Ease::Linear,
            "ease" => Ease::Ease,
            "in" | "ease-in" => Ease::In,
            "out" | "ease-out" => Ease::Out,
            "in-out" | "ease-in-out" => Ease::InOut,
            "spring" => Ease::Spring { stiffness: F(170.0), damping: F(18.0) },
            // The two a designer reaches for that CSS makes you type the numbers of.
            "swift" => Ease::bezier(0.2, 0.0, 0.0, 1.0),
            "back" => Ease::bezier(0.34, 1.56, 0.64, 1.0),
            _ => return None,
        })
    }

    pub fn bezier(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Ease::Bezier([F(x1), F(y1), F(x2), F(y2)])
    }

    /// How far it has got when `t` of its time has gone. 0 at 0 and 1 at 1.
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        if t == 0.0 || t == 1.0 {
            return t;
        }
        match self {
            Ease::Linear => t,
            Ease::Ease => bezier(0.25, 0.1, 0.25, 1.0, t),
            Ease::In => bezier(0.42, 0.0, 1.0, 1.0, t),
            Ease::Out => bezier(0.0, 0.0, 0.58, 1.0, t),
            Ease::InOut => bezier(0.42, 0.0, 0.58, 1.0, t),
            Ease::Bezier([a, b, c, d]) => bezier(a.0, b.0, c.0, d.0, t),
            Ease::Spring { stiffness, damping } => {
                // Let go at 0 a distance of 1 away, over one second of its own.
                let (k, c) = (stiffness.0.max(1.0), damping.0.max(0.1));
                let rate = c / 2.0;
                let left = if k > rate * rate {
                    let w = (k - rate * rate).sqrt();
                    (-rate * t).exp() * ((w * t).cos() + rate / w * (w * t).sin())
                } else {
                    let w = (rate * rate - k).sqrt();
                    let (fast, slow) = (rate + w, rate - w);
                    (fast * (-slow * t).exp() - slow * (-fast * t).exp()) / (fast - slow).max(1e-6)
                };
                // What is left of the swing at the end is taken out over the last
                // of it, so that it stops and is not cut off.
                1.0 - left * (1.0 - t.powi(6))
            }
            Ease::Steps(n) => (t * f32::from(n.max(1))).floor() / f32::from(n.max(1)),
        }
    }
}

/// The height of a curve from (0,0) to (1,1) where it is `x` across.
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let (x1, x2) = (x1.clamp(0.0, 1.0), x2.clamp(0.0, 1.0));
    let at = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    // By halving, which cannot run away as Newton's method does where the curve is
    // level: 16 halvings are closer than a pixel of anything on a screen.
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..16 {
        let mid = (lo + hi) / 2.0;
        if at(x1, x2, mid) < x { lo = mid } else { hi = mid }
    }
    at(y1, y2, (lo + hi) / 2.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Repeat {
    Times(F),
    /// It never ends, so it asks for a frame for as long as it is on screen. For
    /// something that says work is going on, and for nothing that is only pretty.
    Forever,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Direction {
    #[default]
    Forward,
    Backward,
    /// There and back.
    Alternate,
}

/// When something moves, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Timing {
    pub ms: u32,
    /// Before it sets out. Less than nothing is having set out already.
    pub delay: i32,
    pub ease: Ease,
    pub repeat: Repeat,
    pub direction: Direction,
}

impl Default for Timing {
    fn default() -> Self {
        Timing { ms: 200, delay: 0, ease: Ease::default(), repeat: Repeat::Times(F(1.0)), direction: Direction::Forward }
    }
}

/// Where something that moves has got to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phase {
    /// Of one time through, 0 to 1, before any easing.
    pub at: f32,
    /// There is more to come, so somebody has to draw again: in this many
    /// milliseconds, which is 0 unless it is still waiting to set out.
    pub next: Option<f32>,
}

impl Timing {
    pub fn phase(&self, elapsed: f32) -> Phase {
        let t = elapsed - self.delay as f32;
        let turned = |round: u64, at: f32| match self.direction {
            Direction::Forward => at,
            Direction::Backward => 1.0 - at,
            Direction::Alternate if round % 2 == 1 => 1.0 - at,
            Direction::Alternate => at,
        };
        if t < 0.0 {
            return Phase { at: turned(0, 0.0), next: Some(-t) };
        }
        let ms = self.ms.max(1) as f32;
        let times = match self.repeat {
            Repeat::Forever => f32::INFINITY,
            Repeat::Times(F(n)) => n.max(0.0),
        };
        if self.ms == 0 || t >= ms * times {
            // The last moment of the last time through, and not the first of one
            // more: `0.5 times` stops half way.
            let round = (times.min(1e6) - 1e-3).max(0.0).floor();
            return Phase { at: turned(round as u64, (times.min(1e6) - round).clamp(0.0, 1.0)), next: None };
        }
        let through = t / ms;
        Phase { at: turned(through as u64, through.fract()), next: Some(0.0) }
    }

    /// Where it comes to rest, or would if it ever did: what a look without
    /// motion shows.
    pub fn rest(&self) -> f32 {
        let once = Timing { delay: 0, repeat: match self.repeat { Repeat::Forever => Repeat::Times(F(1.0)), n => n }, ..*self };
        once.phase(f32::INFINITY).at
    }
}

/// Places to have got to, each by its share of the time: CSS's `@keyframes`, for
/// one number or one colour.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Track<T> {
    /// In order. A drawing that says none is at 0 and stays there.
    pub keys: Vec<(F, T)>,
    pub timing: Timing,
}

impl<T> Track<T> {
    /// The two keys `at` is between, and how far along it is from one to the other.
    fn between(&self, at: f32) -> Option<(&T, &T, f32)> {
        let next = self.keys.iter().position(|k| k.0 .0 > at);
        let (a, b) = match next {
            _ if self.keys.is_empty() => return None,
            Some(0) => (&self.keys[0], &self.keys[0]),
            Some(i) => (&self.keys[i - 1], &self.keys[i]),
            None => (&self.keys[self.keys.len() - 1], &self.keys[self.keys.len() - 1]),
        };
        let span = b.0 .0 - a.0 .0;
        let t = if span > 0.0 { self.timing.ease.at((at - a.0 .0) / span) } else { 1.0 };
        Some((&a.1, &b.1, t))
    }
}

/// What a drawing is settled against: see [`settle`].
pub struct Scope<'a> {
    /// Milliseconds since it was first drawn.
    pub elapsed: f32,
    /// Nothing moves: everything is where it would come to rest.
    pub still: bool,
    /// A face of the theme.
    pub face: &'a dyn Fn(u8) -> Rgba,
    /// What a face of less than its whole strength is a hint on.
    pub ground: Rgba,
    /// The soonest another frame is wanted, in milliseconds, once settled.
    pub next: Option<f32>,
}

impl Scope<'_> {
    fn phase(&mut self, t: &Timing) -> f32 {
        if self.still {
            return t.rest();
        }
        let p = t.phase(self.elapsed);
        if let Some(n) = p.next {
            self.next = Some(self.next.map_or(n, |m| m.min(n)));
        }
        p.at
    }

    fn num(&mut self, n: &Num) -> f32 {
        match n {
            Num::Is(f) => f.0,
            Num::Moves(t) => {
                let at = self.phase(&t.timing);
                let Some((a, b, t)) = t.between(at) else { return 0.0 };
                // At an end of it. Each can move by itself, and have such ends.
                if std::ptr::eq(a, b) {
                    return self.num(a);
                }
                let (a, b) = (self.num(a), self.num(b));
                a + (b - a) * t
            }
        }
    }

    fn ink(&mut self, i: &Ink) -> Rgba {
        match i {
            Ink::Rgba(c) => c.map(|f| f.0),
            Ink::Face { face, strength, alpha } => {
                let c = mix(self.ground, (self.face)(*face), strength.0);
                [c[0], c[1], c[2], c[3] * alpha.0]
            }
            Ink::Moves(t) => {
                let at = self.phase(&t.timing);
                let Some((a, b, t)) = t.between(at) else { return [0.0; 4] };
                if std::ptr::eq(a, b) {
                    return self.ink(a);
                }
                mix(self.ink(a), self.ink(b), t)
            }
        }
    }
}

/// Go through every number and every colour of something, in an order that depends
/// only on its shape.
pub trait Visit {
    fn num(&mut self, n: &mut Num);
    fn ink(&mut self, i: &mut Ink);
}

impl Visit for Scope<'_> {
    fn num(&mut self, n: &mut Num) {
        if let Num::Moves(_) = n {
            *n = Scope::num(self, n).into();
        }
    }
    fn ink(&mut self, i: &mut Ink) {
        if !matches!(i, Ink::Rgba(_)) {
            *i = Ink::rgba(Scope::ink(self, i));
        }
    }
}

/// `thing` as it is at this moment under this theme: every number a number and
/// every colour a colour.
pub fn settle<T: Parts + Clone>(thing: &T, scope: &mut Scope) -> T {
    let mut now = thing.clone();
    now.parts(scope);
    now
}

/// Whether anything of it ever moves by itself.
pub fn moves<T: Parts + Clone>(thing: &T) -> bool {
    struct Any(bool);
    impl Visit for Any {
        fn num(&mut self, n: &mut Num) {
            self.0 |= matches!(n, Num::Moves(_));
        }
        fn ink(&mut self, i: &mut Ink) {
            self.0 |= matches!(i, Ink::Moves(_));
        }
    }
    let mut any = Any(false);
    thing.clone().parts(&mut any);
    any.0
}

/// Everything about a settled thing that can be half way: its numbers, and its
/// colours four at a time.
fn flat<T: Parts + Clone>(thing: &T) -> Vec<f32> {
    struct Out(Vec<f32>);
    impl Visit for Out {
        fn num(&mut self, n: &mut Num) {
            self.0.push(n.v());
        }
        fn ink(&mut self, i: &mut Ink) {
            // Multiplied, for `mix`'s reason.
            let c = i.v();
            self.0.extend([c[0] * c[3], c[1] * c[3], c[2] * c[3], c[3]]);
        }
    }
    let mut out = Out(Vec::new());
    thing.clone().parts(&mut out);
    out.0
}

/// The other way: `values` put where [`flat`] took them from.
fn unflat<T: Parts>(thing: &mut T, values: &[f32]) {
    struct In<'a>(std::slice::Iter<'a, f32>);
    impl Visit for In<'_> {
        fn num(&mut self, n: &mut Num) {
            if let Some(v) = self.0.next() {
                *n = (*v).into();
            }
        }
        fn ink(&mut self, i: &mut Ink) {
            let c: Vec<f32> = self.0.by_ref().take(4).copied().collect();
            if let [r, g, b, a] = c[..] {
                let k = if a > 0.0 { 1.0 / a } else { 0.0 };
                *i = Ink::rgba([r * k, g * k, b * k, a]);
            }
        }
    }
    thing.parts(&mut In(values.iter()));
}

struct Life {
    born: f64,
    from: Vec<f32>,
    to: Vec<f32>,
    /// What was last drawn, which is where a change sets out from.
    shown: Vec<f32>,
    start: f64,
    seen: u64,
}

/// What each thing that is drawn was like when it was last drawn, by a number that
/// is the same from one frame to the next: CSS's transitions, and the clock its
/// keyframes are run by.
///
/// A thing not drawn for a frame is forgotten, so something that has gone comes
/// back as new, and nothing on a page nobody is looking at is ever kept moving.
#[derive(Default)]
pub struct Lives {
    all: HashMap<u64, Life>,
    frame: u64,
    now: f64,
}

impl Lives {
    /// A new frame, at `now` in milliseconds from any beginning.
    pub fn begin(&mut self, now: f64) {
        self.now = now;
        self.frame += 1;
    }

    pub fn end(&mut self) {
        let frame = self.frame;
        self.all.retain(|_, l| l.seen == frame);
    }

    /// Milliseconds since `id` was first drawn.
    pub fn age(&mut self, id: u64) -> f32 {
        let (now, seen) = (self.now, self.frame);
        let l = self.all.entry(id).or_insert_with(|| Life {
            born: now,
            from: Vec::new(),
            to: Vec::new(),
            shown: Vec::new(),
            start: now,
            seen,
        });
        l.seen = seen;
        (now - l.born) as f32
    }

    /// Move `thing`, which is settled, from what it was to what it is, and answer
    /// how soon another frame is wanted. `enter` is what it sets out from when it
    /// is new; without one it is simply there.
    pub fn change<T: Parts + Clone>(&mut self, id: u64, thing: &mut T, enter: Option<&T>, timing: Option<&Timing>, still: bool) -> Option<f32> {
        let to = flat(thing);
        self.age(id);
        let now = self.now;
        let life = self.all.get_mut(&id)?;
        if life.shown.is_empty() {
            life.shown = enter.map(flat).filter(|e| e.len() == to.len()).unwrap_or_else(|| to.clone());
            life.to = life.shown.clone();
        }
        // One with another number of points in it, or other paint, is another
        // drawing: there is no half way to it.
        if life.to.len() != to.len() {
            life.shown = to.clone();
            life.to = to;
            return None;
        }
        if life.to != to {
            life.from = std::mem::replace(&mut life.to, to);
            life.from.clone_from(&life.shown);
            life.start = now;
        }
        let Some(timing) = timing.filter(|_| !still) else {
            life.shown.clone_from(&life.to);
            return None;
        };
        if life.shown == life.to {
            return None;
        }
        let p = timing.phase((now - life.start) as f32);
        let t = if p.next.is_none() { 1.0 } else { timing.ease.at(p.at) };
        for (s, (a, b)) in life.shown.iter_mut().zip(life.from.iter().zip(&life.to)) {
            *s = if t == 1.0 { *b } else { a + (b - a) * t };
        }
        unflat(thing, &life.shown);
        p.next
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.all.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(elapsed: f32) -> Scope<'static> {
        Scope { elapsed, still: false, face: &|f| [f32::from(f) / 255.0, 0.0, 0.0, 1.0], ground: [0.0, 0.0, 0.0, 1.0], next: None }
    }

    #[test]
    fn every_curve_sets_out_from_nothing_and_arrives() {
        for name in ["linear", "ease", "in", "out", "in-out", "spring", "swift", "back"] {
            let e = Ease::named(name).unwrap();
            assert_eq!((e.at(0.0), e.at(1.0)), (0.0, 1.0), "{name}");
            assert!((e.at(0.999) - 1.0).abs() < 0.02, "{name} is cut off at {}", e.at(0.999));
        }
        // CSS's own numbers for `ease` at the middle.
        assert!((Ease::Ease.at(0.5) - 0.8024).abs() < 0.001);
        assert!(Ease::named("spring").is_some_and(|s| (0..100).any(|i| s.at(i as f32 / 100.0) > 1.02)), "a spring goes past");
        assert_eq!(Ease::Steps(4).at(0.6), 0.5);
    }

    #[test]
    fn a_thing_that_repeats_goes_round_and_one_that_alternates_comes_back() {
        let t = Timing { ms: 100, repeat: Repeat::Times(F(2.0)), direction: Direction::Alternate, ..Timing::default() };
        assert_eq!(t.phase(25.0).at, 0.25);
        assert_eq!(t.phase(125.0).at, 0.75);
        assert_eq!(t.phase(500.0), Phase { at: 0.0, next: None });
        let forever = Timing { repeat: Repeat::Forever, direction: Direction::Forward, ..t };
        assert_eq!(forever.phase(1025.0).next, Some(0.0));
        assert_eq!(forever.rest(), 1.0, "with motion off a spinner stands at its last key");
        let late = Timing { delay: 40, repeat: Repeat::Times(F(1.0)), direction: Direction::Forward, ..t };
        assert_eq!(late.phase(10.0), Phase { at: 0.0, next: Some(30.0) }, "waiting asks for one frame, not for all of them");
    }

    #[test]
    fn a_track_is_where_its_keys_say_and_says_when_it_is_done() {
        let track = Track {
            keys: vec![(F(0.0), Num::from(0.0)), (F(0.5), Num::from(10.0)), (F(1.0), Num::from(0.0))],
            timing: Timing { ms: 100, ease: Ease::Linear, ..Timing::default() },
        };
        let n = Num::Moves(Box::new(track));
        let mut s = scope(25.0);
        assert_eq!(s.num(&n), 5.0);
        assert_eq!(s.next, Some(0.0));
        let mut s = scope(100.0);
        assert_eq!((s.num(&n), s.next), (0.0, None));
    }

    /// Once at each end of it, or sixty of them one in the other are never finished.
    #[test]
    fn a_number_that_moves_inside_of_one_that_moves_is_asked_for_once() {
        let inside = |n: Num| Num::Moves(Box::new(Track { keys: vec![(F(0.0), n)], timing: Timing { ms: 100, ..Timing::default() } }));
        let n = (0..60).fold(Num::from(7.0), |n, _| inside(n));
        assert_eq!(scope(200.0).num(&n), 7.0);
    }

    #[test]
    fn a_face_is_a_hint_on_the_ground_and_still_solid() {
        let mut s = scope(0.0);
        s.ground = [0.0, 1.0, 0.0, 1.0];
        let i = Ink::Face { face: 255, strength: F(0.25), alpha: F(0.5) };
        assert_eq!(s.ink(&i), [0.25, 0.75, 0.0, 0.5]);
    }

    /// A number and a colour, to be moved.
    #[derive(Clone, Debug, PartialEq)]
    struct Dot(Num, Ink);
    impl Parts for Dot {
        fn parts(&mut self, v: &mut dyn Visit) {
            v.num(&mut self.0);
            v.ink(&mut self.1);
        }
    }

    #[test]
    fn a_change_sets_out_from_what_is_on_the_screen_and_stops() {
        let dot = |x: f32| Dot(x.into(), Ink::rgba([1.0, 0.0, 0.0, 1.0]));
        let timing = Timing { ms: 100, ease: Ease::Linear, ..Timing::default() };
        let mut lives = Lives::default();
        let mut at = |ms: f64, to: f32| {
            lives.begin(ms);
            let mut d = dot(to);
            let next = lives.change(7, &mut d, None, Some(&timing), false);
            lives.end();
            (d.0.v(), next)
        };
        assert_eq!(at(0.0, 10.0), (10.0, None), "new, and simply there");
        assert_eq!(at(10.0, 20.0), (10.0, Some(0.0)));
        assert_eq!(at(60.0, 20.0), (15.0, Some(0.0)));
        assert_eq!(at(60.0, 5.0).0, 15.0, "turned back from where it had got to");
        assert_eq!(at(200.0, 5.0), (5.0, None));
        assert_eq!(at(300.0, 5.0), (5.0, None));
        lives.begin(400.0);
        lives.end();
        assert_eq!(lives.len(), 0, "not drawn, so forgotten");
    }

    #[test]
    fn a_new_thing_comes_in_from_what_it_enters_as_unless_nothing_moves() {
        let dot = |x: f32| Dot(x.into(), Ink::default());
        let timing = Timing { ms: 100, ease: Ease::Linear, ..Timing::default() };
        for (still, want) in [(false, 0.0), (true, 8.0)] {
            let mut lives = Lives::default();
            lives.begin(0.0);
            let mut d = dot(8.0);
            lives.change(1, &mut d, Some(&dot(0.0)), Some(&timing), still);
            assert_eq!(d.0.v(), want);
        }
    }
}

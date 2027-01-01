//! The two things a drawing is measured in, a number and a colour, each of which
//! may be a value or something that moves.

use crate::Track;

/// A colour as the painters mix it: red, green, blue and how solid, each from 0
/// to 1, the colour not multiplied by the last.
pub type Rgba = [f32; 4];

/// An `f32` that may be compared and hashed, which is by its bits. A scene is
/// compared with the one it replaces, and a picture kept is found by what it was
/// drawn from.
#[derive(Clone, Copy, Debug, Default)]
pub struct F(pub f32);

impl PartialEq for F {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}
impl Eq for F {}
impl std::hash::Hash for F {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.0.to_bits().hash(h);
    }
}
impl From<f32> for F {
    fn from(v: f32) -> Self {
        // One nothing, so that two drawings that look alike are alike.
        F(if v == 0.0 { 0.0 } else { v })
    }
}

/// A number of a drawing. Lengths are in the drawing's own units, angles in
/// degrees and clockwise, shares of something from 0 to 1.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Num {
    Is(F),
    Moves(Box<Track<Num>>),
}

impl Num {
    /// What it is, or starts at if it moves. After [`crate::settle`] every number
    /// is one that is.
    pub fn v(&self) -> f32 {
        match self {
            Num::Is(f) => f.0,
            Num::Moves(t) => t.keys.first().map_or(0.0, |k| k.1.v()),
        }
    }
}

impl Default for Num {
    fn default() -> Self {
        Num::Is(F(0.0))
    }
}
impl From<f32> for Num {
    fn from(v: f32) -> Self {
        Num::Is(v.into())
    }
}
impl From<i32> for Num {
    fn from(v: i32) -> Self {
        (v as f32).into()
    }
}

/// A colour of a drawing: one written out, or one the theme has, so that a drawing
/// follows the theme as text does.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ink {
    Rgba([F; 4]),
    /// A face of the theme, by its number, or one of the inks `zemacs-gui` counts
    /// on from there.
    Face {
        face: u8,
        /// How far from the page's ground towards the face, 0 to 1: a colour that
        /// is still solid, for a ground that should be a hint of the accent.
        strength: F,
        alpha: F,
    },
    Moves(Box<Track<Ink>>),
}

impl Ink {
    pub fn face(face: u8) -> Self {
        Ink::Face { face, strength: F(1.0), alpha: F(1.0) }
    }

    pub fn rgba(c: Rgba) -> Self {
        Ink::Rgba(c.map(F::from))
    }

    /// What it is, once settled: a face nobody has looked up is nothing at all.
    pub fn v(&self) -> Rgba {
        match self {
            Ink::Rgba(c) => c.map(|f| f.0),
            Ink::Face { .. } => [0.0; 4],
            Ink::Moves(t) => t.keys.first().map_or([0.0; 4], |k| k.1.v()),
        }
    }
}

impl Default for Ink {
    fn default() -> Self {
        Ink::Rgba([F(0.0); 4])
    }
}

/// `t` of the way from `a` to `b`, as CSS goes: by how much of each colour is
/// *seen*, so that something fading to clear does not go through the black that
/// `transparent` is written with.
pub fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let alpha = a[3] + (b[3] - a[3]) * t;
    if alpha <= 0.0 {
        return [0.0; 4];
    }
    let part = |i: usize| (a[i] * a[3] * (1.0 - t) + b[i] * b[3] * t) / alpha;
    [part(0), part(1), part(2), alpha]
}

/// A colour written out: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb(…)`,
/// `hsl(…)`, `transparent`, `white` or `black`. The other hundred and forty names
/// of CSS are left out: a drawing that wants a named colour wants the theme's.
pub fn colour(s: &str) -> Option<Rgba> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let digits: Option<Vec<u32>> = hex.chars().map(|c| c.to_digit(16)).collect();
        let digits = digits?;
        let one = |i: usize| digits.get(i).map_or(1.0, |d| (d * 17) as f32 / 255.0);
        let two = |i: usize| digits.get(i * 2).map_or(1.0, |d| (d * 16 + digits[i * 2 + 1]) as f32 / 255.0);
        return match digits.len() {
            3 | 4 => Some([one(0), one(1), one(2), one(3)]),
            6 | 8 => Some([two(0), two(1), two(2), two(3)]),
            _ => None,
        };
    }
    let lower = s.to_ascii_lowercase();
    match lower.as_str() {
        "transparent" => return Some([0.0; 4]),
        "white" => return Some([1.0; 4]),
        "black" => return Some([0.0, 0.0, 0.0, 1.0]),
        _ => {}
    }
    let (name, rest) = lower.split_once('(')?;
    let parts: Vec<(f32, bool)> = rest
        .strip_suffix(')')?
        .split([',', ' ', '/'])
        .filter(|p| !p.is_empty())
        .map(|p| match p.strip_suffix('%') {
            Some(n) => n.parse().ok().map(|n: f32| (n / 100.0, true)),
            None => p.trim_end_matches("deg").parse().ok().map(|n| (n, false)),
        })
        // `nan` and `inf` are numbers to Rust, and never equal to what they were: a
        // change of colour that is under way for ever.
        .map(|n| n.filter(|n| n.0.is_finite()))
        .collect::<Option<_>>()?;
    if parts.len() < 3 {
        return None;
    }
    let alpha = parts.get(3).map_or(1.0, |p| p.0);
    let byte = |(n, share): (f32, bool)| if share { n } else { n / 255.0 };
    match name {
        "rgb" | "rgba" => Some([byte(parts[0]), byte(parts[1]), byte(parts[2]), alpha]),
        "hsl" | "hsla" => {
            let [r, g, b] = hsl(parts[0].0, parts[1].0, parts[2].0);
            Some([r, g, b, alpha])
        }
        _ => None,
    }
}

/// Hue in degrees, saturation and lightness from 0 to 1.
pub fn hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let a = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n| {
        let k = (n + h.rem_euclid(360.0) / 30.0) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_read_in_every_spelling_a_style_sheet_has_for_it() {
        let red = Some([1.0, 0.0, 0.0, 1.0]);
        for s in ["#f00", "#ff0000", "#FF0000FF", "rgb(255, 0, 0)", "rgb(100% 0% 0%)", "hsl(0, 100%, 50%)"] {
            assert_eq!(colour(s), red, "{s}");
        }
        assert_eq!(colour("#0008").map(|c| (c[3] * 255.0).round()), Some(136.0));
        assert_eq!(colour("rgba(0,0,0,.5)"), Some([0.0, 0.0, 0.0, 0.5]));
        for s in ["", "#12", "#12345", "#ggg", "red(", "rgb(1,2)", "mauve", "rgb(nan,0,0)", "hsl(0,inf%,1%)"] {
            assert_eq!(colour(s), None, "{s}");
        }
    }

    #[test]
    fn fading_to_nothing_does_not_go_through_black() {
        let half = mix([1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 0.0], 0.5);
        assert_eq!(half, [1.0, 0.0, 0.0, 0.5]);
    }
}

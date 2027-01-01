//! What a drawing is: its shapes, what they are filled and outlined with, the
//! shadows and the light around them, how they are turned, cut, blended and
//! blurred, and how all of that moves. What CSS, SVG and a canvas let a page say,
//! as plain values that can be compared, kept and tested with no window open.
//!
//! Nothing here draws. `crates/render` does, twice over: with the graphics card
//! (`engine/gpu.rs`) and without one (`engine/soft.rs`), to the same picture. And
//! nothing here knows Lisp: `crates/lisp/src/graphics.rs` reads these values out of
//! printed forms, and `docs/graphics.org` is what an author of one reads.
//!
//! The two ways in:
//!
//! - [`Style`]: how a *box* looks, whatever is in it. `zemacs-gui` puts one on a
//!   block, and the renderer paints it where layout put the box.
//! - [`Canvas`]: a drawing of its own, a list of [`Item`]s in its own units.
//!
//! Lengths are in points unless a canvas says how many of its own units it is
//! across. A colour is written out or is a face of the theme with a strength
//! ([`Ink`]). Any number and any colour may move by itself ([`Track`]), and any
//! box or item may go smoothly from what it was to what it is ([`Fx::transition`]).
//!
//! - `value.rs`: numbers and colours, and reading a colour
//! - `motion.rs`: easing, keyframes, transitions: [`settle`] and [`Lives`]
//! - `path.rs`: outlines, SVG's path language, transforms, and what is inside one
//! - `lib.rs`: everything made of those

mod motion;
mod path;
mod value;

pub use motion::{moves, settle, Direction, Ease, Lives, Phase, Repeat, Scope, Timing, Track, Visit};
pub use path::{fit_radii, Affine, Flat, Path, Seg};
pub use value::{colour, hsl, mix, Ink, Num, Rgba, F};

use std::sync::Arc;

/// An integer Lisp chose, handed back when the pointer does something to what
/// carries it: `zemacs_gui::Tag`.
pub type Tag = i64;
/// A bitmap by the number core keeps it under: `zemacs_gui::ImageId`.
pub type ImageId = u64;
pub type Point = [Num; 2];

/// What an area is filled with.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Paint {
    Solid(Ink),
    /// Along a line: by `angle` across the shape's own box, as CSS has it (0 is up,
    /// 90 to the right), or from one point of that box to another when `line` says
    /// so, each a share of it both ways.
    Linear { angle: Num, line: Option<[Point; 2]>, stops: Vec<Stop>, spread: Spread, print: Print },
    /// Out from `at`, a share of the shape's box each way, to `radius` of the way
    /// to its farthest corner. Round however long the box is, unless `fit`.
    Radial { at: Point, radius: Num, fit: bool, stops: Vec<Stop>, spread: Spread, print: Print },
    /// Round `at`, clockwise from `from` degrees, 0 being up.
    Conic { at: Point, from: Num, stops: Vec<Stop>, spread: Spread, print: Print },
    Image { image: ImageId, fit: Fit, opacity: Num },
    /// Whatever a program for the graphics card says, at every pixel.
    Shader(Shader),
}

impl Default for Paint {
    fn default() -> Self {
        Paint::Solid(Ink::default())
    }
}

/// A colour, and how far along it is all of it, 0 to 1.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Stop {
    pub at: Num,
    pub ink: Ink,
}

/// What is past the last stop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Spread {
    /// The last colour.
    #[default]
    Pad,
    Repeat,
    /// The same backwards, and forwards again.
    Reflect,
}

/// How the colours between two stops are made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Print {
    /// By mixing them.
    #[default]
    Smooth,
    /// Out of the two and nothing between, in squares this many units a side, as on a
    /// machine with four colours: more and more of the second, in the order a 4 by 4
    /// matrix has.
    Dither(F),
    /// The same in round dots, on lines this many units apart that slope as a
    /// newspaper's do.
    Halftone(F),
}

/// How a picture fills a box it is not the shape of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Fit {
    /// All of the box, and what does not fit is cut off.
    #[default]
    Cover,
    /// All of the picture, with room left over.
    Contain,
    /// Pulled out of shape.
    Stretch,
    /// Again and again from the top left corner, each this wide.
    Tile(Num),
}

/// A fragment shader: `docs/graphics.org` says what it is given and what it is to
/// answer. Lisp's or a file's, compiled once however many places it fills.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shader {
    pub source: Source,
    /// Numbers and colours of the author's own, `u.arg[0]` and on, `u.ink[0]` and on.
    pub args: Vec<Num>,
    pub inks: Vec<Ink>,
    /// Frames a second at most. 0 is a picture that does not move, which is drawn
    /// again only when something else is.
    pub fps: u8,
    /// Seconds of its own to one of ours.
    pub speed: Num,
    /// How many of the pixels each way it is worked out for, in percent. A picture
    /// with nothing sharp in it looks the same at 50, for a quarter of the work.
    pub detail: u8,
    /// What is there instead without a graphics card, or when it will not compile.
    pub fallback: Box<Paint>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// A file, by its whole path. Read again when it changes, so that a shader can
    /// be written with its picture on the screen.
    File(Arc<str>),
    Text(Arc<str>),
}

/// Colours that a theme does not name and every theme has, made out of its page and
/// its text. Their numbers are past those of its faces.
pub mod ink {
    /// Three strengths of text.
    pub const TEXT: u8 = 200;
    pub const SECONDARY: u8 = 201;
    pub const TERTIARY: u8 = 202;
    /// The page, and what is a shade off it: a card on it, a listing set into it, a
    /// control.
    pub const PAGE: u8 = 203;
    pub const CARD: u8 = 204;
    pub const SUNKEN: u8 = 205;
    pub const CONTROL: u8 = 206;
    /// A hairline.
    pub const LINE: u8 = 207;
    /// Words on the accent.
    pub const ON_ACCENT: u8 = 208;
    /// The one that stands out: what a theme's look says it is.
    pub const ACCENT: u8 = 209;
    /// What a shadow is drawn in: a dark of the page's own hue.
    pub const SHADE: u8 = 210;

    pub const NAMES: [(&str, u8); 11] = [
        ("text", TEXT),
        ("secondary", SECONDARY),
        ("tertiary", TERTIARY),
        ("page", PAGE),
        ("card", CARD),
        ("sunken", SUNKEN),
        ("control", CONTROL),
        ("line", LINE),
        ("on-accent", ON_ACCENT),
        ("accent", ACCENT),
        ("shade", SHADE),
    ];
}

/// The corners of a box from the top left, clockwise.
pub type Radii = [Num; 4];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Rect { x: Num, y: Num, w: Num, h: Num, radii: Radii },
    Ellipse { cx: Num, cy: Num, rx: Num, ry: Num },
    /// Through the points, or a smooth curve through them, and back to the first
    /// if it is closed. Two of them are a line.
    Line { points: Vec<Point>, closed: bool, smooth: bool },
    /// Part of an ellipse, from `from` degrees and `sweep` of them on, clockwise
    /// from the top. A `pie` goes by the middle, so that it can be filled.
    Arc { cx: Num, cy: Num, rx: Num, ry: Num, from: Num, sweep: Num, pie: bool },
    Path(Path),
}

impl Default for Shape {
    fn default() -> Self {
        Shape::Path(Path::default())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Cap {
    #[default]
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Join {
    #[default]
    Miter,
    Round,
    Bevel,
}

/// Which side of an outline its line is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Side {
    #[default]
    Middle,
    /// Within the shape, as the border of a box is.
    Inside,
    Outside,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Stroke {
    pub paint: Paint,
    pub width: Num,
    pub cap: Cap,
    pub join: Join,
    pub side: Side,
    /// Drawn, not drawn, drawn: lengths along it.
    pub dashes: Vec<Num>,
    pub offset: Num,
    /// The part of it that is drawn, by its length: 0 to 1 is all, and moving the
    /// second from 0 is a line being drawn.
    pub trim: [Num; 2],
}

impl Default for Stroke {
    fn default() -> Self {
        Stroke {
            paint: Paint::default(),
            width: 1.into(),
            cap: Cap::default(),
            join: Join::default(),
            side: Side::default(),
            dashes: Vec::new(),
            offset: 0.into(),
            trim: [0.into(), 1.into()],
        }
    }
}

/// One of CSS's: a copy of the shape, `spread` larger, moved and blurred. With no
/// offset and a colour of its own it is a glow.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Shadow {
    pub x: Num,
    pub y: Num,
    pub blur: Num,
    pub spread: Num,
    pub ink: Ink,
    /// Falling into the shape from its edges, and not out of it.
    pub inset: bool,
}

/// What is done to a picture once it is drawn, in the order they are written. As
/// in CSS 1 is no change, except to a blur, which is in units, and a hue, which is
/// in degrees.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    Blur(Num),
    Brightness(Num),
    Contrast(Num),
    Saturate(Num),
    Hue(Num),
    /// 0 is no change, and 1 is all the way.
    Grayscale(Num),
    Invert(Num),
}

/// How a picture goes with what is under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Dodge,
    Burn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    /// Light on light.
    Add,
}

impl Blend {
    pub const NAMES: [(&'static str, Blend); 13] = [
        ("normal", Blend::Normal),
        ("multiply", Blend::Multiply),
        ("screen", Blend::Screen),
        ("overlay", Blend::Overlay),
        ("darken", Blend::Darken),
        ("lighten", Blend::Lighten),
        ("color-dodge", Blend::Dodge),
        ("color-burn", Blend::Burn),
        ("hard-light", Blend::HardLight),
        ("soft-light", Blend::SoftLight),
        ("difference", Blend::Difference),
        ("exclusion", Blend::Exclusion),
        ("add", Blend::Add),
    ];

    pub fn named(name: &str) -> Option<Blend> {
        Blend::NAMES.iter().find(|n| n.0 == name).map(|n| n.1)
    }
}

/// One step of a [`Transform`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Turn {
    Move(Num, Num),
    Scale(Num, Num),
    Rotate(Num),
    Skew(Num, Num),
}

/// Steps, the last done first, as CSS and SVG have them, about a point of the box
/// it is on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Transform {
    pub turns: Vec<Turn>,
    /// A share of the box each way: the middle, unless it says.
    pub origin: Point,
}

impl Default for Transform {
    fn default() -> Self {
        Transform { turns: Vec::new(), origin: [0.5.into(), 0.5.into()] }
    }
}

/// What is done to a thing as a whole, and to everything in it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Fx {
    pub opacity: Num,
    pub shadows: Vec<Shadow>,
    pub transform: Transform,
    pub filters: Vec<Filter>,
    /// Done to what is behind it, seen through it: a blur here is frosted glass.
    pub backdrop: Vec<Filter>,
    pub blend: Blend,
    /// Only what is inside this is drawn. In the thing's own units.
    pub clip: Option<Shape>,
    /// Drawn as solid as this is there.
    pub mask: Option<Arc<Item>>,
    /// How it goes from what it was to what it is when it changes. `None` is at once.
    pub transition: Option<Timing>,
}

impl Default for Fx {
    fn default() -> Self {
        Fx {
            opacity: 1.into(),
            shadows: Vec::new(),
            transform: Transform::default(),
            filters: Vec::new(),
            backdrop: Vec::new(),
            blend: Blend::default(),
            clip: None,
            mask: None,
            transition: None,
        }
    }
}

/// Which way a line of text goes from its `x`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Anchor {
    #[default]
    Start,
    Middle,
    End,
}

/// What of a line of text is at its `y`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sits {
    #[default]
    Baseline,
    Top,
    Middle,
    Bottom,
}

/// The editor's three faces: `zemacs_gui::Family`, which this crate cannot name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Face {
    Mono,
    Prose,
    #[default]
    Ui,
}

/// One line of text. Its fill, its outline and its shadows are the [`Item`]'s, so a
/// heading can be filled with a gradient as anything can.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Text {
    pub text: String,
    pub at: Point,
    /// The height of its type, in units.
    pub size: Num,
    pub face: Face,
    pub bold: bool,
    pub italic: bool,
    /// Between the letters, on top of what the face has.
    pub spacing: Num,
    pub anchor: Anchor,
    pub sits: Sits,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Shape(Shape),
    Text(Text),
    Image { image: ImageId, x: Num, y: Num, w: Num, h: Num },
    /// Things done to as one.
    Group(Vec<Item>),
}

/// One thing in a [`Canvas`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Item {
    pub kind: Kind,
    /// The first at the bottom.
    pub fill: Vec<Paint>,
    pub stroke: Option<Stroke>,
    pub fx: Fx,
    pub tag: Option<Tag>,
    /// What tells it from the others when the drawing changes, so that a bar of a
    /// chart moves to its new height and not into its neighbour's place. Its place
    /// in the list, unless it says.
    pub key: Option<u64>,
    /// What it is while the pointer is on it, and what it comes in from.
    pub over: Option<Arc<Item>>,
    pub enter: Option<Arc<Item>>,
}

impl Item {
    pub fn new(kind: Kind) -> Self {
        Item { kind, fill: Vec::new(), stroke: None, fx: Fx::default(), tag: None, key: None, over: None, enter: None }
    }

    pub fn shape(shape: Shape) -> Self {
        Self::new(Kind::Shape(shape))
    }

    pub fn fill(mut self, paint: Paint) -> Self {
        self.fill.push(paint);
        self
    }
}

/// How a box looks: everything CSS says about one but where it is, which is
/// layout's. An empty one draws nothing and costs nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    /// `None` is whatever the look gives a box of that kind.
    pub radii: Option<Radii>,
    /// Its ground, the first at the bottom.
    pub fill: Vec<Paint>,
    /// Drawn inside the edge, whatever its `side` says.
    pub border: Option<Stroke>,
    pub fx: Fx,
    /// See [`Item`]'s.
    pub key: Option<u64>,
    pub over: Option<Arc<Style>>,
    pub enter: Option<Arc<Style>>,
}

impl Style {
    /// Whether what is in the box is done to along with it, and so has to be drawn
    /// apart first: everything of [`Fx`] but the shadows and the glass.
    pub fn holds(&self) -> bool {
        let fx = &self.fx;
        fx.opacity != 1.into()
            || !fx.transform.turns.is_empty()
            || !fx.filters.is_empty()
            || fx.blend != Blend::Normal
            || fx.clip.is_some()
            || fx.mask.is_some()
    }
}

/// A drawing: things from the back to the front, in units of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Canvas {
    pub items: Vec<Item>,
    /// How many units it is across and down, fitted into its place whole and in
    /// the middle, as an SVG's `viewBox` is. `None` is points, from the top left.
    pub units: Option<[F; 2]>,
    /// For every item that does not say one of its own.
    pub transition: Option<Timing>,
    /// Told where the pointer is while it is on the canvas, and while it is held
    /// down, in the drawing's units.
    pub hover: Option<Tag>,
    pub drag: Option<Tag>,
}

impl Paint {
    /// Every bitmap it names, for whoever keeps them while they are on the screen. Here
    /// and below also those of the `over` and the `enter`, which are on it a moment later.
    pub fn images(&self, found: &mut dyn FnMut(ImageId)) {
        match self {
            Paint::Image { image, .. } => found(*image),
            Paint::Shader(s) => s.fallback.images(found),
            _ => {}
        }
    }
}

impl Style {
    pub fn images(&self, found: &mut dyn FnMut(ImageId)) {
        self.fill.iter().chain(self.border.as_ref().map(|s| &s.paint)).for_each(|p| p.images(found));
        self.fx.mask.iter().for_each(|m| m.images(found));
        self.over.iter().chain(&self.enter).for_each(|s| s.images(found));
    }
}

impl Item {
    pub fn images(&self, found: &mut dyn FnMut(ImageId)) {
        match &self.kind {
            Kind::Image { image, .. } => found(*image),
            Kind::Group(items) => items.iter().for_each(|i| i.images(found)),
            _ => {}
        }
        self.fill.iter().chain(self.stroke.as_ref().map(|s| &s.paint)).for_each(|p| p.images(found));
        self.fx.mask.iter().for_each(|m| m.images(found));
        self.over.iter().chain(&self.enter).for_each(|i| i.images(found));
    }
}

/// Something with numbers and colours in it: what [`settle`] and [`Lives`] go
/// through. Always in the same order for the same shape, and never into the
/// `over`, the `enter` or the children of an item, which are drawings of their own.
pub trait Parts {
    fn parts(&mut self, v: &mut dyn Visit);
}

impl Parts for Paint {
    fn parts(&mut self, v: &mut dyn Visit) {
        let along = |stops: &mut Vec<Stop>, v: &mut dyn Visit| {
            for s in stops {
                v.num(&mut s.at);
                v.ink(&mut s.ink);
            }
        };
        match self {
            Paint::Solid(i) => v.ink(i),
            Paint::Linear { angle, line, stops, .. } => {
                v.num(angle);
                line.iter_mut().flatten().flatten().for_each(|n| v.num(n));
                along(stops, v);
            }
            Paint::Radial { at, radius, stops, .. } => {
                at.iter_mut().for_each(|n| v.num(n));
                v.num(radius);
                along(stops, v);
            }
            Paint::Conic { at, from, stops, .. } => {
                at.iter_mut().for_each(|n| v.num(n));
                v.num(from);
                along(stops, v);
            }
            Paint::Image { fit, opacity, .. } => {
                if let Fit::Tile(n) = fit {
                    v.num(n);
                }
                v.num(opacity);
            }
            Paint::Shader(s) => {
                s.args.iter_mut().for_each(|n| v.num(n));
                s.inks.iter_mut().for_each(|i| v.ink(i));
                v.num(&mut s.speed);
                s.fallback.parts(v);
            }
        }
    }
}

impl Parts for Shape {
    fn parts(&mut self, v: &mut dyn Visit) {
        match self {
            Shape::Rect { x, y, w, h, radii } => {
                [x, y, w, h].into_iter().chain(radii).for_each(|n| v.num(n));
            }
            Shape::Ellipse { cx, cy, rx, ry } => [cx, cy, rx, ry].into_iter().for_each(|n| v.num(n)),
            Shape::Line { points, .. } => points.iter_mut().flatten().for_each(|n| v.num(n)),
            Shape::Arc { cx, cy, rx, ry, from, sweep, .. } => {
                [cx, cy, rx, ry, from, sweep].into_iter().for_each(|n| v.num(n));
            }
            Shape::Path(p) => p.numbers(&mut |n| v.num(n)),
        }
    }
}

impl Parts for Stroke {
    fn parts(&mut self, v: &mut dyn Visit) {
        self.paint.parts(v);
        v.num(&mut self.width);
        self.dashes.iter_mut().for_each(|n| v.num(n));
        v.num(&mut self.offset);
        self.trim.iter_mut().for_each(|n| v.num(n));
    }
}

impl Parts for Fx {
    fn parts(&mut self, v: &mut dyn Visit) {
        v.num(&mut self.opacity);
        for s in &mut self.shadows {
            [&mut s.x, &mut s.y, &mut s.blur, &mut s.spread].into_iter().for_each(|n| v.num(n));
            v.ink(&mut s.ink);
        }
        for t in &mut self.transform.turns {
            match t {
                Turn::Move(a, b) | Turn::Scale(a, b) | Turn::Skew(a, b) => [a, b].into_iter().for_each(|n| v.num(n)),
                Turn::Rotate(a) => v.num(a),
            }
        }
        self.transform.origin.iter_mut().for_each(|n| v.num(n));
        for f in self.filters.iter_mut().chain(&mut self.backdrop) {
            match f {
                Filter::Blur(n)
                | Filter::Brightness(n)
                | Filter::Contrast(n)
                | Filter::Saturate(n)
                | Filter::Hue(n)
                | Filter::Grayscale(n)
                | Filter::Invert(n) => v.num(n),
            }
        }
        if let Some(c) = &mut self.clip {
            c.parts(v);
        }
        if let Some(m) = &mut self.mask {
            Arc::make_mut(m).parts(v);
        }
    }
}

impl Parts for Item {
    fn parts(&mut self, v: &mut dyn Visit) {
        match &mut self.kind {
            Kind::Shape(s) => s.parts(v),
            Kind::Text(t) => {
                t.at.iter_mut().for_each(|n| v.num(n));
                v.num(&mut t.size);
                v.num(&mut t.spacing);
            }
            Kind::Image { x, y, w, h, .. } => [x, y, w, h].into_iter().for_each(|n| v.num(n)),
            Kind::Group(_) => {}
        }
        self.fill.iter_mut().for_each(|p| p.parts(v));
        if let Some(s) = &mut self.stroke {
            s.parts(v);
        }
        self.fx.parts(v);
    }
}

impl Parts for Style {
    fn parts(&mut self, v: &mut dyn Visit) {
        self.radii.iter_mut().flatten().for_each(|n| v.num(n));
        self.fill.iter_mut().for_each(|p| p.parts(v));
        if let Some(s) = &mut self.border {
            s.parts(v);
        }
        self.fx.parts(v);
    }
}

impl Transform {
    /// The whole of it as one, for a thing whose box is `[x, y, w, h]`.
    pub fn affine(&self, [x, y, w, h]: [f32; 4]) -> Affine {
        if self.turns.is_empty() {
            return Affine::ID;
        }
        let (ox, oy) = (x + w * self.origin[0].v(), y + h * self.origin[1].v());
        let mut at = Affine::shift(ox, oy);
        for t in &self.turns {
            at = at.then_inside(match t {
                Turn::Move(x, y) => Affine::shift(x.v(), y.v()),
                Turn::Scale(x, y) => Affine([x.v(), 0.0, 0.0, y.v(), 0.0, 0.0]),
                Turn::Rotate(a) => Affine::turn(a.v()),
                Turn::Skew(x, y) => Affine([1.0, y.v().to_radians().tan(), x.v().to_radians().tan(), 1.0, 0.0, 0.0]),
            });
        }
        at.then_inside(Affine::shift(-ox, -oy))
    }
}

/// The matrix a colour goes through under a row of [`Filter`]s that are not blurs,
/// four rows of five: how much of red, green, blue and alpha goes into each, and
/// what is added. For a colour that is not multiplied by its alpha.
pub fn colour_matrix(filters: &[Filter]) -> [f32; 20] {
    let grey = [0.2126f32, 0.7152, 0.0722];
    let mut m = [0.0; 20];
    for i in 0..4 {
        m[i * 6] = 1.0;
    }
    let three = |rows: [[f32; 3]; 3], add: f32| {
        let mut n = [0.0; 20];
        for (r, row) in rows.iter().enumerate() {
            n[r * 5..r * 5 + 3].copy_from_slice(row);
            n[r * 5 + 4] = add;
        }
        n[18] = 1.0;
        n
    };
    let level = |k: f32, add: f32| three([[k, 0.0, 0.0], [0.0, k, 0.0], [0.0, 0.0, k]], add);
    let towards_grey = |k: f32| {
        three(std::array::from_fn(|r| std::array::from_fn(|c| grey[c] * (1.0 - k) + if r == c { k } else { 0.0 })), 0.0)
    };
    for f in filters {
        let n = match f {
            Filter::Blur(_) => continue,
            Filter::Brightness(k) => level(k.v().max(0.0), 0.0),
            Filter::Contrast(k) => level(k.v().max(0.0), 0.5 - 0.5 * k.v().max(0.0)),
            Filter::Saturate(k) => towards_grey(k.v().max(0.0)),
            Filter::Grayscale(k) => towards_grey(1.0 - k.v().clamp(0.0, 1.0)),
            Filter::Invert(k) => level(1.0 - 2.0 * k.v().clamp(0.0, 1.0), k.v().clamp(0.0, 1.0)),
            Filter::Hue(a) => {
                // The specification's own: turned about the grey axis with the
                // weights of brightness kept, which are rounder numbers than ours.
                let (s, c) = a.v().to_radians().sin_cos();
                three(
                    [
                        [0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928],
                        [0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283],
                        [0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072],
                    ],
                    0.0,
                )
            }
        };
        let was = m;
        for r in 0..4 {
            for c in 0..5 {
                m[r * 5 + c] = (0..4).map(|k| n[r * 5 + k] * was[k * 5 + c]).sum::<f32>() + if c == 4 { n[r * 5 + 4] } else { 0.0 };
            }
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_is_the_same_as_another_written_the_same() {
        let dot = |x: f32| {
            Item::shape(Shape::Ellipse { cx: x.into(), cy: 0.into(), rx: 4.into(), ry: 4.into() })
                .fill(Paint::Solid(Ink::face(3)))
        };
        assert_eq!(dot(1.0), dot(1.0));
        assert_ne!(dot(1.0), dot(1.5));
        assert_eq!(dot(0.0), dot(-0.0));
    }

    #[test]
    fn steps_of_a_transform_are_done_from_the_last_about_the_middle() {
        let t = Transform { turns: vec![Turn::Move(10.into(), 0.into()), Turn::Rotate(90.into())], ..Transform::default() };
        let at = t.affine([0.0, 0.0, 20.0, 20.0]);
        // The top left corner goes to the top right, and then ten along.
        let (x, y) = at.apply(0.0, 0.0);
        assert!((x - 30.0).abs() < 1e-4 && y.abs() < 1e-4, "{x} {y}");
    }

    #[test]
    fn filters_are_one_matrix_in_their_order() {
        let through = |fs: &[Filter], c: [f32; 3]| {
            let m = colour_matrix(fs);
            std::array::from_fn::<f32, 3, _>(|r| (0..3).map(|k| m[r * 5 + k] * c[k]).sum::<f32>() + m[r * 5 + 3] + m[r * 5 + 4])
        };
        assert_eq!(through(&[], [0.2, 0.4, 0.6]), [0.2, 0.4, 0.6]);
        let g = through(&[Filter::Grayscale(1.into())], [1.0, 0.0, 0.0]);
        assert!((g[0] - 0.2126).abs() < 1e-5 && g[0] == g[1] && g[1] == g[2]);
        let doubled_then_inverted = through(&[Filter::Brightness(2.into()), Filter::Invert(1.into())], [0.25, 0.0, 0.5]);
        assert_eq!(doubled_then_inverted, [0.5, 1.0, 0.0]);
        let round = through(&[Filter::Hue(360.into())], [0.2, 0.4, 0.6]);
        assert!(round.iter().zip([0.2, 0.4, 0.6]).all(|(a, b)| (a - b).abs() < 1e-4));
    }

    #[test]
    fn a_box_is_drawn_apart_only_when_what_is_in_it_is_touched() {
        let mut s = Style { fill: vec![Paint::Solid(Ink::face(1))], ..Style::default() };
        s.fx.shadows.push(Shadow::default());
        s.fx.backdrop.push(Filter::Blur(8.into()));
        assert!(!s.holds());
        s.fx.opacity = 0.5.into();
        assert!(s.holds());
    }
}

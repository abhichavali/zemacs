//! Drawings: what `zemacs_paint` says, put on the screen through `engine/`.
//!
//! Two things come here. A [`Canvas`] is a drawing in a box of its own, and
//! [`Renderer::draw_canvas`] draws it. A [`Style`] is how somebody else's box
//! looks, and goes round whatever that somebody draws in it:
//! [`Renderer::begin_style`] before, [`Renderer::end_style`] after.
//!
//! Every frame each item is *settled*: the numbers that move are where they are at
//! this moment, the ones that have just changed are on their way, and the faces are
//! the theme's colours. Then it is drawn as what is left, which is plain numbers.
//! No Lisp has a part in any of that. What something is remembered by from one frame
//! to the next is a number made of its canvas and its place in it.

use super::*;
use engine::{Back, Fill, Form, Pen, Program, Stamp, Traces};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zemacs_core::look::Backdrop;
use zemacs_core::EditorCommand;
use zemacs_paint::{
    self as paint, colour_matrix, ink, moves, settle, Affine, Canvas, Filter, Fit, Fx, Item, Kind, Lives, Paint, Path, Scope,
    Shader, Shape, Side, Source, Style as BoxStyle, Tag, Timing, F,
};

/// What a drawing asks of where it is: the theme's colours by their numbers, and the
/// bitmaps core keeps.
#[derive(Clone, Default)]
pub(crate) struct Around<'e> {
    /// Nobody, for a backdrop, which is drawn in places that have no editor at hand.
    editor: Option<&'e Editor>,
    faces: Vec<[f32; 3]>,
    /// The ones of [`ink`], from `ink::TEXT` on.
    inks: [[f32; 3]; ink::NAMES.len()],
}

impl<'e> Around<'e> {
    pub(crate) fn new(editor: &'e Editor) -> Self {
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let page = scene_paint::Inks::new(editor);
        let accent = page.accent;
        let theme = &editor.theme;
        // What a page calls them, and the two a drawing has besides.
        let mut inks = [accent; ink::NAMES.len()];
        inks[..page.inks.len()].copy_from_slice(&page.inks);
        inks[usize::from(ink::SHADE - ink::TEXT)] = mix(bg, [0.0; 3], 0.85);
        Around {
            editor: Some(editor),
            // In the order of their numbers, which is the order of the list.
            faces: HlKind::ALL.map(|k| if k == HlKind::Accent { accent } else { crate::git_marks::face_color(theme, k, fg) }).to_vec(),
            inks,
        }
    }

    /// The same, for longer than the editor is lent for.
    fn kept(&self) -> Around<'static> {
        Around { editor: None, faces: self.faces.clone(), inks: self.inks }
    }

    fn face(&self, n: u8) -> [f32; 3] {
        let own = n.checked_sub(ink::TEXT).and_then(|i| self.inks.get(usize::from(i)));
        // A number that came from arithmetic in Lisp may name nothing.
        *own.or_else(|| self.faces.get(usize::from(n))).unwrap_or(&self.inks[0])
    }

    fn ground(&self) -> [f32; 3] {
        self.inks[usize::from(ink::PAGE - ink::TEXT)]
    }

    fn image(&self, id: ImageId) -> Option<&'e Image> {
        self.editor?.image(id)
    }
}

/// Something of a drawing the pointer can be on.
struct Target {
    /// It, and the groups it is in, from the outside.
    owners: Vec<u64>,
    tag: Option<Tag>,
    shape: Shape,
    back: Affine,
    /// How far from its line counts as on it, where it has one.
    reach: f32,
    filled: bool,
    clip: Area,
}

/// A canvas that wants to know where the pointer is.
struct Pad {
    id: u64,
    back: Affine,
    area: Area,
    clip: Area,
    hover: Option<Tag>,
    drag: Option<Tag>,
}

/// What the drawings on screen remember from one frame to the next.
pub(crate) struct Studio {
    traces: Traces,
    lives: Lives,
    /// Every shader's clock: one for all, so that a page redrawn does not start it
    /// again.
    since: Instant,
    pointer: Option<(i32, i32)>,
    targets: Vec<Target>,
    pads: Vec<Pad>,
    /// What the pointer was on when this frame began, by what the last one drew.
    hot: Vec<u64>,
    /// The canvas the button went down on.
    held: Option<u64>,
    /// Fonts at the sizes drawings ask for, which are any.
    type_: HashMap<(FaceKey, u16), Option<Face>>,
    /// The shaders of files: what was in it, and when that was looked at.
    files: HashMap<Arc<str>, File>,
    /// The ones that will not compile, by their text, and what there is to say.
    broken: HashMap<u64, String>,
    troubles: Vec<String>,
    /// The programs drawn with in this frame.
    used: Vec<u64>,
    plates: Vec<Plate>,
    /// What shaders go by: seconds in which somebody was there to see them.
    clock: f32,
    ticked: Instant,
    /// When something last happened, and what the editor's count of that was.
    stirred: (Instant, u64),
    depth: u32,
    /// The next frame is to be a picture of everything where it is going.
    rest: bool,
    /// Which page is being drawn, for the numbers of what is on it.
    page: u64,
    /// Something in the last frame was not where it was going, or never will be.
    lively: bool,
}

/// What a shader made, to be drawn from until it would make something else.
struct Plate {
    program: u64,
    /// Everything it was given, in one number.
    given: u64,
    size: (u32, u32),
    tex: Texture<'static>,
    used: bool,
}

struct File {
    text: Arc<str>,
    id: u64,
    changed: Option<std::time::SystemTime>,
    looked: Instant,
}

impl Studio {
    pub(crate) fn new() -> Self {
        Studio {
            traces: Traces::default(),
            lives: Lives::default(),
            since: Instant::now(),
            pointer: None,
            targets: Vec::new(),
            pads: Vec::new(),
            hot: Vec::new(),
            held: None,
            type_: HashMap::new(),
            files: HashMap::new(),
            broken: HashMap::new(),
            troubles: Vec::new(),
            used: Vec::new(),
            plates: Vec::new(),
            clock: AT_REST,
            ticked: Instant::now(),
            stirred: (Instant::now(), 0),
            depth: 0,
            rest: false,
            page: 0,
            lively: false,
        }
    }

    pub(crate) fn settle(&mut self) {
        self.rest = true;
    }

    /// What is drawn next is on the page of this buffer.
    pub(crate) fn turn_to(&mut self, page: BufferId) {
        self.page = page as u64;
    }

    /// What is drawn next is row `n` of a list on that page, until [`Studio::turn_back`]
    /// is given what this answers.
    pub(crate) fn turn_to_row(&mut self, n: u32) -> u64 {
        let here = self.page;
        self.page = inside(here, u64::from(n) | 1 << 62);
        here
    }

    pub(crate) fn turn_back(&mut self, page: u64) {
        self.page = page;
    }

    /// Another font, so every size of the old one is no use.
    pub(crate) fn forget(&mut self) {
        self.type_.clear();
    }

    fn under(&self, x: i32, y: i32) -> Option<&Target> {
        self.targets.iter().rev().find(|t| {
            let (lx, ly) = t.back.apply(x as f32 + 0.5, y as f32 + 0.5);
            within(t.clip, x, y) && t.shape.hit(lx, ly, t.reach, t.filled)
        })
    }
}

fn within(a: Area, x: i32, y: i32) -> bool {
    x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h
}

/// The next number along from `id`: what a thing inside another is remembered by.
fn inside(id: u64, n: u64) -> u64 {
    (id ^ n.wrapping_add(0x9e37_79b9_7f4a_7c15)).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(23)
}

/// What is being drawn with: from the drawing's units to pixels, and how solid.
#[derive(Clone, Copy)]
struct Hand {
    out: Affine,
    alpha: f32,
}

/// A shape on its way to the canvas.
enum Geo<'a> {
    Box([f32; 4], [f32; 4]),
    /// A box with another, whose corners are round, taken out of it.
    Notch([f32; 4], [f32; 4], f32),
    Path(&'a Path, Option<Pen>),
    /// Pieces of text, each a word already set: which font, which words, where.
    Text(&'a [Print]),
}

struct Print {
    key: (FaceKey, u16),
    text: String,
    at: [f32; 4],
}

/// A box whose style is being drawn, to be handed to [`Renderer::end_style`].
#[must_use]
pub(crate) struct Styled(Option<(Fx, Hand, [f32; 4], u64)>);

impl Renderer {
    // --- a frame ----------------------------------------------------------

    /// Before anything is drawn. A shader that would not compile in the frame before
    /// is said here, where there is an editor to say it in.
    pub(crate) fn begin_art(&mut self, editor: &mut Editor) {
        for t in std::mem::take(&mut self.studio.troubles) {
            editor.apply(EditorCommand::Message(t));
        }
        let now = self.motions.now();
        let watched = self.canvas.is_watched();
        let unrun = self.canvas.unrun();
        let s = &mut self.studio;
        s.plates.retain(|p| !unrun.contains(&p.tex.serial()));
        if editor.generation != s.stirred.1 {
            s.stirred = (now, editor.generation);
        }
        // Not on from where it would have been, or a window that comes back to the
        // front jumps.
        if watched && now.duration_since(s.stirred.0) < AWAKE {
            s.clock = (s.clock + now.duration_since(s.ticked).as_secs_f32().min(0.25)) % 3600.0;
        }
        s.ticked = now;
        s.lives.begin(now.duration_since(s.since).as_secs_f64() * 1000.0);
        s.traces.begin();
        s.hot.clear();
        if let Some((x, y)) = s.pointer {
            s.hot = s.under(x, y).map(|t| t.owners.clone()).unwrap_or_default();
        }
        s.targets.clear();
        s.pads.clear();
        s.used.clear();
        s.lively = false;
    }

    /// The end of the frame: forget what was not in it.
    pub(crate) fn end_art(&mut self) {
        let s = &mut self.studio;
        s.lives.end();
        s.traces.end();
        s.plates.retain(|p| p.used);
        s.plates.iter_mut().for_each(|p| p.used = false);
        s.rest = false;
        if !s.troubles.is_empty() {
            self.wake_in(Duration::ZERO);
        }
        self.canvas.keep_programs(&self.studio.used);
        // All of what the shapes were, in one word. See `List::digest`.
        self.mark([TAG_ART, self.canvas.digest(), 0, 0]);
    }

    /// Whether anything moves in this look at all.
    fn still(&self) -> bool {
        self.look.motion == zemacs_core::look::Motion::None || self.studio.rest
    }

    /// Another frame in `ms`, unless nobody could see it.
    fn again(&mut self, ms: Option<f32>) {
        let Some(ms) = ms else { return };
        self.studio.lively = true;
        // Never at once: a display has a next moment of its own, and a window
        // without one would spin.
        if self.canvas.can_be_seen() {
            self.wake_in(Duration::from_secs_f32(ms.max(6.0) / 1000.0));
        }
    }

    /// Whether the last frame was of something under way, for a picture that is to be
    /// of the editor at rest. A shader or an animation that never ends is that too.
    pub fn lively(&self) -> bool {
        self.moving() || self.studio.lively
    }

    // --- the pointer --------------------------------------------------------

    /// The pointer is here, or in another window. A frame is drawn for it if something
    /// lights up at that or goes out.
    pub(crate) fn draw_pointer(&mut self, at: Option<(i32, i32)>) {
        let s = &mut self.studio;
        s.pointer = at;
        let hot = at.and_then(|(x, y)| s.under(x, y)).map(|t| t.owners.as_slice()).unwrap_or_default();
        if hot != s.hot {
            self.wake_in(Duration::ZERO);
        }
    }

    /// The button went down on a canvas that is dragged on, and is down.
    pub fn drawing_held(&self) -> bool {
        self.studio.held.is_some()
    }

    /// The tag of the part of a drawing at this point, if it has one there. `None`
    /// where there is no drawing.
    pub fn drawing_at(&self, x: i32, y: i32) -> Option<Option<Tag>> {
        let on_one = self.studio.pads.iter().any(|p| within(p.area, x, y) && within(p.clip, x, y));
        let tag = self.studio.under(x, y).map(|t| t.tag);
        tag.or(on_one.then_some(None))
    }

    /// Where the pointer is on the canvas under it, in that drawing's units, for
    /// whoever asked to be told while it is `down` there or only passing: the tag to
    /// call, and the place. While it is down it stays on the canvas it went down on,
    /// wherever it goes.
    pub fn drawing_point(&mut self, x: i32, y: i32, down: Option<bool>) -> Option<(Tag, f32, f32)> {
        let s = &mut self.studio;
        let here = |p: &&Pad| within(p.area, x, y) && within(p.clip, x, y);
        if down == Some(true) {
            s.held = s.pads.iter().rev().find(here).filter(|p| p.drag.is_some()).map(|p| p.id);
        }
        let held = s.held;
        if down == Some(false) {
            s.held = None;
        }
        let (pad, tag) = match held {
            Some(id) => s.pads.iter().find(|p| p.id == id).map(|p| (p, p.drag))?,
            None => s.pads.iter().rev().find(here).map(|p| (p, p.hover))?,
        };
        let (px, py) = pad.back.apply(x as f32 + 0.5, y as f32 + 0.5);
        Some((tag?, px, py))
    }

    // --- a drawing ----------------------------------------------------------

    /// Draw `canvas` in `area`. `node` is which of its page's nodes it is, by which it
    /// is remembered from one frame to the next.
    pub(crate) fn draw_canvas(&mut self, canvas: &Canvas, node: usize, area: Area, around: &Around) {
        if area.w <= 0 || area.h <= 0 {
            return;
        }
        let Some(clip) = self.clip_within(area) else { return };
        let id = inside(self.studio.page, node as u64);
        let (w, h) = (area.w as f32, area.h as f32);
        let corner = Affine::shift(area.x as f32, area.y as f32);
        let out = match canvas.units {
            Some([uw, uh]) if uw.0 > 0.0 && uh.0 > 0.0 => {
                let k = (w / uw.0).min(h / uh.0);
                corner.then_inside(Affine::shift((w - uw.0 * k) / 2.0, (h - uh.0 * k) / 2.0)).then_inside(Affine::scale(k))
            }
            _ => corner.then_inside(Affine::scale(self.density)),
        };
        if let Some(back) = out.inverse() {
            self.studio.pads.push(Pad { id, back, area, clip, hover: canvas.hover, drag: canvas.drag });
        }
        let restore = self.canvas.clip_rect();
        self.set_clip(clip);
        let hand = Hand { out, alpha: self.alpha };
        self.items(&canvas.items, id, &[], hand, canvas.transition.as_ref(), around);
        self.canvas.set_clip_rect(restore);
        self.mark([TAG_ART, id, pack(area.x, area.y), pack(area.w, area.h)]);
    }

    /// The part of `a` that may be drawn on now.
    pub(crate) fn clip_within(&self, a: Area) -> Option<Area> {
        use sdl3::render::ClippingRect as C;
        let r = Rect::new(a.x, a.y, a.w.max(1) as u32, a.h.max(1) as u32);
        let r = match self.canvas.clip_rect() {
            C::Some(c) => c.intersection(r)?,
            C::Zero => return None,
            C::None => r,
        };
        Some(Area { x: r.x(), y: r.y(), w: r.width() as i32, h: r.height() as i32 })
    }

    fn items(&mut self, items: &[Item], id: u64, owners: &[u64], hand: Hand, all: Option<&Timing>, around: &Around) {
        for (n, item) in items.iter().enumerate() {
            // A key of its own is kept apart from the places of those without one.
            let id = inside(id, item.key.map_or(n as u64, |k| k ^ (1 << 63)));
            self.item(item, id, owners, hand, all, around);
        }
    }

    /// `thing` at this moment, on its way there from what it was.
    fn now<T: paint::Parts + Clone>(&mut self, thing: &T, enter: Option<&T>, id: u64, timing: Option<&Timing>, around: &Around) -> T {
        let still = self.still();
        let solid = |[r, g, b]: [f32; 3]| [r, g, b, 1.0];
        let face = |n: u8| solid(around.face(n));
        // Only what moves needs to know how old it is.
        let elapsed = if moves(thing) { self.studio.lives.age(id) } else { 0.0 };
        let mut scope = Scope { elapsed, still, face: &face, ground: solid(around.ground()), next: None };
        let mut now = settle(thing, &mut scope);
        let mut next = scope.next;
        // What moves by itself is somewhere else in every frame, and a way there from
        // where it was would never get anywhere.
        if timing.is_some() && !moves(thing) {
            let enter = enter.map(|e| settle(e, &mut Scope { elapsed: 0.0, still: true, face: &face, ground: solid(around.ground()), next: None }));
            let then = self.studio.lives.change(id, &mut now, enter.as_ref(), timing, still);
            next = match (next, then) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        }
        self.again(next);
        now
    }

    fn item(&mut self, item: &Item, id: u64, owners: &[u64], hand: Hand, all: Option<&Timing>, around: &Around) {
        if self.studio.depth > 32 {
            return; // a drawing in a drawing in a drawing, and somebody's mistake
        }
        let owners: Vec<u64> = owners.iter().copied().chain([id]).collect();
        let lit = item.over.as_deref().filter(|_| self.studio.hot.contains(&id));
        let timing = item.fx.transition.as_ref().or(all);
        let it = self.now(lit.unwrap_or(item), item.enter.as_deref(), id, timing, around);
        let k = hand.out.size();
        let prints = match &it.kind {
            Kind::Text(t) => self.set_type(t, None, &hand),
            _ => Vec::new(),
        };
        let box_ = match &it.kind {
            Kind::Text(_) => frame_of(&prints),
            kind => bounds(kind),
        };
        let hand = Hand { out: hand.out.then_inside(it.fx.transform.affine(box_)), ..hand };

        // What the pointer could be on.
        if it.tag.is_some() || item.over.is_some() || (owners.len() > 1 && !matches!(it.kind, Kind::Group(_))) {
            let [x, y, w, h] = box_.map(paint::Num::from);
            let shape = match &it.kind {
                Kind::Shape(s) => Some(s.clone()),
                Kind::Group(_) => None,
                _ => Some(Shape::Rect { x, y, w, h, radii: Default::default() }),
            };
            if let (Some(shape), Some(back), Some(clip)) = (shape, hand.out.inverse(), self.clip_within(FULL)) {
                let line = it.stroke.as_ref().map_or(0.0, |s| s.width.v() / 2.0);
                let filled = !it.fill.is_empty() || !matches!(it.kind, Kind::Shape(_));
                // A thin line is no mark for a mouse, so it counts a little more
                // than it is.
                let reach = if line > 0.0 { line + 3.0 * self.density / k.max(1e-3) } else { 0.0 };
                self.studio.targets.push(Target { owners: owners.clone(), tag: it.tag, shape, back, reach, filled, clip });
            }
        }

        let parts = it.fill.len() + usize::from(it.stroke.is_some()) + it.fx.shadows.len() + 2 * usize::from(matches!(it.kind, Kind::Group(_)));
        let (hand, apart) = self.begin_fx(&it.fx, hand, parts > 1);
        self.studio.depth += 1;
        match &it.kind {
            Kind::Shape(shape) => {
                let path;
                let geo = match plain(shape) {
                    Some((at, radii)) => Geo::Box(at, radii),
                    None => {
                        path = Path::of(shape);
                        Geo::Path(&path, None)
                    }
                };
                self.dressed(&geo, box_, &it.fill, it.stroke.as_ref(), &it.fx, hand, around);
            }
            Kind::Text(t) => {
                let geo = Geo::Text(&prints);
                self.dressed(&geo, box_, &it.fill, None, &it.fx, hand, around);
                if let Some(s) = &it.stroke {
                    let line = self.set_type(t, Some(s.width.v() / 2.0), &hand);
                    self.fill_with(&Geo::Text(&line), &s.paint, box_, hand, around);
                }
            }
            Kind::Image { image, x, y, w, h } => {
                let at = [x.v(), y.v(), w.v(), h.v()];
                self.dressed(&Geo::Box(at, [0.0; 4]), box_, &[], None, &it.fx, hand, around);
                self.picture(*image, at, [0.0; 4], &Fit::Stretch, 1.0, hand, around);
            }
            Kind::Group(items) => self.items(items, id, &owners, hand, all, around),
        }
        self.studio.depth -= 1;
        if apart {
            self.end_fx(&it.fx, id, hand, Affine::ID, around);
        }
    }

    // --- a box --------------------------------------------------------------

    /// Draw the shadows, the glass and the ground of a box at `area`, with corners
    /// of `radius` pixels unless it says its own. What is drawn until
    /// [`Renderer::end_style`] is in it, and is faded, turned and blurred with it.
    ///
    /// `lift` is how far off the page it stands, and `under` the colour it is on.
    /// Answers the colour its own ground leaves there, for the words on it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn begin_style(&mut self, style: &BoxStyle, node: usize, area: Area, radius: i32, lift: i32, under: [f32; 3], around: &Around) -> (Styled, Option<[f32; 3]>) {
        let id = inside(self.studio.page, style.key.map_or(node as u64, |k| k ^ (1 << 63)));
        if area.w <= 0 || area.h <= 0 {
            return (Styled(None), None);
        }
        let points = self.density;
        let over = self.studio.pointer.is_some_and(|(x, y)| within(area, x, y) && self.clip_within(FULL).is_some_and(|c| within(c, x, y)));
        if style.over.is_some() {
            // Not a target, which only the topmost of is lit: a card is lit while the
            // pointer is on a button in it.
            self.studio.targets.retain(|t| t.owners != [id]);
        }
        let wanted = style.over.as_deref().filter(|_| over).unwrap_or(style);
        let s = self.now(wanted, style.enter.as_deref(), id, style.fx.transition.as_ref(), around);
        let out = Affine::shift(area.x as f32, area.y as f32).then_inside(Affine::scale(points));
        let at = [0.0, 0.0, area.w as f32 / points, area.h as f32 / points];
        let radii = s.radii.as_ref().map_or([radius as f32 / points; 4], |r| r.each_ref().map(paint::Num::v));
        let hand = Hand { out, alpha: self.alpha };
        let holds = s.holds();
        let (hand, _) = self.begin_fx(&s.fx, hand, holds);
        let was = (self.alpha, holds);
        if holds {
            // It is the layer that is faint, and not each thing on it.
            self.alpha = 1.0;
        }
        if lift > 0 {
            let round = (radii.iter().fold(0.0f32, |a, r| a.max(*r)) * points).round() as i32;
            self.faded(hand.alpha / self.alpha.max(1e-3), |me| me.cast_round(area, round, lift, !s.fx.backdrop.is_empty()));
        }
        self.dressed(&Geo::Box(at, radii), at, &s.fill, s.border.as_ref(), &s.fx, hand, around);
        let ground = s.fill.iter().filter_map(mean).fold(None, |on, [r, g, b, a]| Some(mix(on.unwrap_or(under), [r, g, b], a)));
        (Styled(was.1.then_some((s.fx, Hand { out, alpha: was.0 }, at, id))), ground)
    }

    pub(crate) fn end_style(&mut self, styled: Styled, around: &Around) {
        let Some((fx, hand, at, id)) = styled.0 else { return };
        // The transform is about the box, in points; the layer is in pixels.
        let turn = fx.transform.affine(at);
        let turn = match (turn == Affine::ID, hand.out.inverse()) {
            (false, Some(back)) => hand.out.then_inside(turn).then_inside(back),
            _ => Affine::ID,
        };
        self.end_fx(&fx, id, hand, turn, around);
        self.alpha = hand.alpha;
    }

    // --- what is done to a thing as a whole ----------------------------------

    /// The glass behind it is `dressed`'s, which knows the shape. Here: whether it
    /// has to be drawn apart, and what with.
    fn begin_fx(&mut self, fx: &Fx, hand: Hand, many: bool) -> (Hand, bool) {
        let opacity = fx.opacity.v().clamp(0.0, 1.0);
        let apart = (opacity < 1.0 && many) || !fx.filters.is_empty() || fx.blend != paint::Blend::Normal || fx.clip.is_some() || fx.mask.is_some();
        if !apart {
            return (Hand { alpha: hand.alpha * opacity, ..hand }, false);
        }
        self.canvas.push();
        (Hand { alpha: 1.0, ..hand }, true)
    }

    fn end_fx(&mut self, fx: &Fx, id: u64, hand: Hand, turn: Affine, around: &Around) {
        let alone = Hand { alpha: 1.0, ..hand };
        if let Some(shape) = &fx.clip {
            self.canvas.push();
            let path;
            let geo = match plain(shape) {
                Some((at, radii)) => Geo::Box(at, radii),
                None => {
                    path = Path::of(shape);
                    Geo::Path(&path, None)
                }
            };
            self.put(&geo, Fill::Ink([1.0; 4]), alone);
            self.canvas.pop(Back { mask: true, ..Back::default() });
        }
        if let Some(mask) = &fx.mask {
            self.canvas.push();
            self.item(mask, inside(id, u64::MAX), &[], alone, None, around);
            self.canvas.pop(Back { mask: true, ..Back::default() });
        }
        let k = hand.out.size();
        // Both of what fades it: its own, and the panel it is in fading in.
        let outer = if self.studio.depth == 0 || turn != Affine::ID { hand.alpha } else { 1.0 };
        self.canvas.pop(Back {
            opacity: fx.opacity.v().clamp(0.0, 1.0) * outer,
            blend: fx.blend,
            blur: blur_of(&fx.filters) * k,
            colours: recoloured(&fx.filters),
            turn,
            ..Back::default()
        });
    }

    /// A shape with everything CSS puts on a box, in CSS's order.
    #[allow(clippy::too_many_arguments)]
    fn dressed(&mut self, geo: &Geo, frame: [f32; 4], fill: &[Paint], stroke: Option<&paint::Stroke>, fx: &Fx, hand: Hand, around: &Around) {
        for s in fx.shadows.iter().rev().filter(|s| !s.inset) {
            self.shadow(geo, s, hand);
        }
        if !fx.backdrop.is_empty() {
            self.glass(geo, &fx.backdrop, hand);
        }
        // The ground stops half way under a solid border, for the reason in
        // `Renderer::framed`.
        let under = match (geo, stroke) {
            (Geo::Box(at, radii), Some(s)) if s.side == Side::Inside && solid(&s.paint) && s.dashes.is_empty() && whole(s) => {
                let by = -s.width.v() / 2.0;
                Some(Geo::Box(grown(*at, by), radii.map(|r| if r > 0.0 { (r + by).max(0.0) } else { 0.0 })))
            }
            _ => None,
        };
        for p in fill {
            self.fill_with(under.as_ref().unwrap_or(geo), p, frame, hand, around);
        }
        for s in fx.shadows.iter().rev().filter(|s| s.inset) {
            if let Geo::Box(at, radii) = geo {
                let hole = grown([at[0] + s.x.v(), at[1] + s.y.v(), at[2], at[3]], -s.spread.v());
                let hole_radii = radii.map(|r| (r - s.spread.v()).max(0.0));
                let form = Form::Inset { at: *at, radii: *radii, hole, hole_radii, blur: s.blur.v().max(0.0) / 2.0 };
                self.stamp(form, Fill::Ink(s.ink.v()), hand);
            }
        }
        if let Some(s) = stroke {
            self.stroke_with(geo, s, frame, hand, around);
        }
    }

    fn stamp(&mut self, form: Form, fill: Fill, hand: Hand) {
        self.canvas.stamp(&Stamp { form, fill, out: hand.out, alpha: hand.alpha });
        self.draws += 1;
    }

    /// Fill a shape with something that is not a picture or a program.
    fn put(&mut self, geo: &Geo, fill: Fill, hand: Hand) {
        match geo {
            Geo::Box(at, radii) => self.stamp(Form::full(*at, *radii), fill, hand),
            Geo::Notch(at, hole, r) => {
                let form = Form::Inset { at: *at, radii: [0.0; 4], hole: *hole, hole_radii: [*r; 4], blur: 0.0 };
                self.stamp(form, fill, hand);
            }
            Geo::Path(path, pen) => {
                let most = self.canvas.window().size_in_pixels();
                let Renderer { studio, canvas, textures, .. } = self;
                if let Some(t) = studio.traces.of(textures, path, pen.as_ref(), &hand.out, most) {
                    canvas.stamp(&Stamp { form: Form::Mask { tex: &t.tex, at: t.at(&hand.out) }, fill, out: hand.out, alpha: hand.alpha });
                }
                self.draws += 1;
            }
            Geo::Text(prints) => {
                let Renderer { studio, canvas, textures, .. } = self;
                for p in *prints {
                    let Some(Some(face)) = studio.type_.get_mut(&p.key) else { continue };
                    let Some((tex, _, _)) = face.word(textures, &p.text) else { continue };
                    let fill = match &fill {
                        Fill::Ink(c) => Fill::Ink(*c),
                        Fill::Paint(p, f) => Fill::Paint(p, *f),
                        Fill::Picture { .. } => continue,
                    };
                    canvas.stamp(&Stamp { form: Form::Print { tex, at: p.at }, fill, out: hand.out, alpha: hand.alpha });
                    self.draws += 1;
                }
            }
        }
    }

    fn fill_with(&mut self, geo: &Geo, with: &Paint, frame: [f32; 4], hand: Hand, around: &Around) {
        match (with, geo) {
            (Paint::Image { image, fit, opacity }, Geo::Box(at, radii)) => {
                self.picture(*image, *at, *radii, fit, opacity.v(), hand, around);
            }
            (Paint::Shader(s), Geo::Box(..) | Geo::Notch(..)) => self.program(s, geo, frame, hand, around),
            // Neither can be cut out by a texture as it is drawn, having one of its
            // own: it is drawn on a layer, and the layer cut out.
            (Paint::Image { .. } | Paint::Shader(_), _) => {
                self.canvas.push();
                self.fill_with(&Geo::Box(frame, [0.0; 4]), with, frame, Hand { alpha: 1.0, ..hand }, around);
                self.canvas.push();
                self.put(geo, Fill::Ink([1.0; 4]), Hand { alpha: 1.0, ..hand });
                self.canvas.pop(Back { mask: true, ..Back::default() });
                self.canvas.pop(Back { opacity: hand.alpha, ..Back::default() });
            }
            _ => self.put(geo, Fill::Paint(with, frame), hand),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn picture(&mut self, id: ImageId, at: [f32; 4], radii: [f32; 4], fit: &Fit, alpha: f32, hand: Hand, around: &Around) {
        let known = self.images.get(&id).and_then(|t| t.as_ref()).map(Texture::size);
        let Some((iw, ih)) = known.or_else(|| around.image(id).map(|i| (i.width, i.height))) else { return };
        let (iw, ih) = (iw.max(1) as f32, ih.max(1) as f32);
        let [x, y, w, h] = at;
        let sized = |k: f32| [x + (w - iw * k) / 2.0, y + (h - ih * k) / 2.0, iw * k, ih * k];
        let (place, shown) = match fit {
            Fit::Stretch => (at, at),
            Fit::Cover => (sized((w / iw).max(h / ih)), at),
            Fit::Contain => {
                let p = sized((w / iw).min(h / ih));
                (p, p)
            }
            Fit::Tile(n) => ([x, y, n.v().max(0.1), n.v().max(0.1) * ih / iw], at),
        };
        let Renderer { images, textures, canvas, .. } = self;
        let made = images.entry(id).or_insert_with(|| around.image(id).and_then(|image| image_texture(textures, image)));
        let Some(tex) = made else { return };
        let fill = Fill::Picture { tex, at: place, tile: matches!(fit, Fit::Tile(_)), alpha };
        canvas.stamp(&Stamp { form: Form::full(shown, radii), fill, out: hand.out, alpha: hand.alpha });
        self.draws += 1;
    }

    fn shadow(&mut self, geo: &Geo, s: &paint::Shadow, hand: Hand) {
        let (dx, dy, spread, sigma) = (s.x.v(), s.y.v(), s.spread.v(), s.blur.v().max(0.0) / 2.0);
        let ink = s.ink.v();
        if ink[3] <= 0.0 {
            return;
        }
        match geo {
            Geo::Box(at, radii) => {
                let moved = grown([at[0] + dx, at[1] + dy, at[2], at[3]], spread);
                // A square corner stays one however far it spreads.
                let round = radii.map(|r| if r > 0.0 { (r + spread).max(0.0) } else { 0.0 });
                self.stamp(Form::Shadow { over: Some((*at, *radii)), at: moved, radii: round, blur: sigma }, Fill::Ink(ink), hand);
            }
            // Anything else casts itself, drawn apart and blurred. ponytail: it does
            // not spread, which for a shape that is not a box is another outline to
            // work out; `glow` on one is a wider blur.
            _ => {
                let moved = Hand { out: hand.out.then_inside(Affine::shift(dx, dy)), alpha: 1.0 };
                self.canvas.push();
                self.put(geo, Fill::Ink(ink), moved);
                self.canvas.pop(Back { blur: sigma * hand.out.size(), opacity: hand.alpha, ..Back::default() });
            }
        }
    }

    /// What is behind a shape, seen through it.
    fn glass(&mut self, geo: &Geo, filters: &[Filter], hand: Hand) {
        let blur = blur_of(filters) * hand.out.size();
        let colours = recoloured(filters);
        match geo {
            Geo::Box(at, radii) => {
                let s = Stamp { form: Form::full(*at, *radii), fill: Fill::Ink([1.0; 4]), out: hand.out, alpha: hand.alpha };
                self.canvas.glass(&s, blur, colours.as_ref());
                self.draws += 1;
            }
            // ponytail: only a box can be of glass. A path would need its texture and
            // the picture behind it in one draw, or a layer between; nobody has
            // asked for a window in the shape of a star.
            _ => {}
        }
    }

    fn stroke_with(&mut self, geo: &Geo, s: &paint::Stroke, frame: [f32; 4], hand: Hand, around: &Around) {
        let w = s.width.v();
        if w <= 0.0 {
            return;
        }
        let simple = s.dashes.is_empty() && whole(s) && !matches!(s.paint, Paint::Image { .. } | Paint::Shader(_));
        let pen = Pen {
            width: F::from(w),
            cap: s.cap,
            join: s.join,
            side: s.side,
            dashes: s.dashes.iter().map(|d| F::from(d.v())).collect(),
            offset: F::from(s.offset.v()),
            trim: s.trim.each_ref().map(|t| F::from(t.v())),
        };
        match geo {
            Geo::Box(at, radii) if simple => {
                let out = match s.side {
                    Side::Inside => 0.0,
                    Side::Middle => w / 2.0,
                    Side::Outside => w,
                };
                // As a box that much larger with its line inside it, so that a square
                // corner has a square line round it.
                let round = s.join == paint::Join::Round;
                let radii = radii.map(|r| if r > 0.0 || round { r + out } else { 0.0 });
                self.stamp(Form::Box { at: grown(*at, out), radii, band: (-w, 0.0) }, Fill::Paint(&s.paint, frame), hand);
            }
            Geo::Box(at, radii) => {
                let [x, y, w, h] = at.map(paint::Num::from);
                let path = Path::of(&Shape::Rect { x, y, w, h, radii: radii.map(paint::Num::from) });
                self.fill_with(&Geo::Path(&path, Some(pen)), &s.paint, grown(frame, s.width.v()), hand, around);
            }
            Geo::Path(path, _) => {
                // A gradient is measured on the shape; a picture has to reach past it
                // to the outer edge of the line.
                let frame = if matches!(s.paint, Paint::Image { .. } | Paint::Shader(_)) { grown(frame, w) } else { frame };
                self.fill_with(&Geo::Path(path, Some(pen)), &s.paint, frame, hand, around);
            }
            Geo::Text(_) | Geo::Notch(..) => {}
        }
    }

    // --- type ---------------------------------------------------------------

    /// A line of text, set: its words and where each goes, in the drawing's units.
    /// With `line`, only its outline, that far to each side.
    ///
    /// ponytail: in the one face it names. A character that face has not is not
    /// looked for in the others, as `Renderer::glyph_face` does for a page's text.
    fn set_type(&mut self, t: &paint::Text, line: Option<f32>, hand: &Hand) -> Vec<Print> {
        let scale = hand.out.size();
        let wanted = t.size.v() * scale;
        if wanted < 1.0 || t.text.is_empty() {
            return Vec::new();
        }
        // ponytail: a line of more letters than fit on any screen is set up to there.
        // Each is measured and is a picture, in every frame.
        let text = t.text.char_indices().nth(4096).map_or(t.text.as_str(), |(at, _)| &t.text[..at]);
        // Past the largest a font is opened at, it is stretched.
        let px = wanted.round().clamp(4.0, 400.0);
        let [a, b, c, ..] = hand.out.0;
        // Upright, a pixel of the type is a pixel of the screen, whatever the size
        // was rounded by: text that is stretched a hundredth is blurred all over.
        let unit = if b == 0.0 && c == 0.0 && a > 0.0 && wanted <= 400.0 { 1.0 / scale } else { t.size.v() / px };
        let family = match t.face {
            paint::Face::Mono => Family::Mono,
            paint::Face::Prose => Family::Prose,
            paint::Face::Ui => Family::Ui,
        };
        let cut = Cut { pct: 100, bold: t.bold, italic: t.italic, family };
        let key = on_this_box(face_key(px as u16, cut), self.prose_path.as_deref(), self.ui_path.as_deref());
        let wide = line.map_or(0, |l| (l / unit).round().clamp(1.0, 100.0) as u16);
        let key = (FaceKey { point_size: px as u16, ..key }, wide);
        // Closed when there are many, since a size that moves is a font for each
        // frame of the way.
        if self.studio.type_.len() >= 24 && !self.studio.type_.contains_key(&key) {
            self.studio.type_.clear();
        }
        let path = face_file(key.0, &self.font_path, self.prose_path.as_deref(), self.ui_path.as_deref());
        let slot = self.studio.type_.entry(key).or_insert_with(|| {
            let mut face = open_face(path, key.0).ok()?;
            if key.1 > 0 {
                face.font.outlined(i32::from(key.1));
            }
            Some(face)
        });
        let Some(face) = slot else { return Vec::new() };
        let spacing = t.spacing.v();
        let pieces: Vec<String> = if spacing == 0.0 { vec![text.to_string()] } else { text.chars().map(String::from).collect() };
        // The outline makes a letter wider and not the space it takes up.
        let long = |s: &str| (face.word_width(s) - if line.is_some() && s != " " { 0.0 } else { 0.0 }) * unit;
        let widths: Vec<f32> = pieces.iter().map(|p| long(p) + spacing).collect();
        let total = widths.iter().sum::<f32>() - if pieces.len() > 1 { spacing } else { 0.0 };
        let (ascent, high) = (face.font.ascent() as f32 * unit, face.font.line_spacing() as f32 * unit);
        let x = t.at[0].v()
            - match t.anchor {
                paint::Anchor::Start => 0.0,
                paint::Anchor::Middle => total / 2.0,
                paint::Anchor::End => total,
            };
        let y = t.at[1].v()
            - match t.sits {
                paint::Sits::Baseline => ascent,
                paint::Sits::Top => 0.0,
                paint::Sits::Middle => high / 2.0,
                paint::Sits::Bottom => high,
            };
        let blank = face.space.round() * unit;
        let rim = f32::from(wide) * unit;
        let mut pen = x;
        let mut out = Vec::new();
        for (text, w) in pieces.into_iter().zip(widths) {
            if !text.trim().is_empty() {
                if let Some((_, tw, th)) = face.word(self.textures, &text) {
                    let mut at = [pen - blank - rim, y - rim, *tw as f32 * unit, *th as f32 * unit];
                    if unit * scale == 1.0 || (unit * scale - 1.0).abs() < 1e-4 {
                        // On a whole pixel, as all the editor's text is.
                        let [_, _, _, _, e, f] = hand.out.0;
                        at[0] = ((at[0] * scale + e).round() - e) / scale;
                        at[1] = ((at[1] * scale + f).round() - f) / scale;
                    }
                    out.push(Print { key, text, at });
                }
            }
            pen += w;
        }
        out
    }

    // --- shaders --------------------------------------------------------------

    /// Something filled by an author's shader, or by what the author named instead.
    /// `frame` is the box it is measured on.
    fn program(&mut self, s: &Shader, geo: &Geo, frame: [f32; 4], hand: Hand, around: &Around) {
        let Some(id) = self.shader(&s.source) else {
            if !matches!(*s.fallback, Paint::Shader(_)) {
                self.fill_with(geo, &s.fallback, frame, hand, around);
            }
            return;
        };
        let [x, y, w, h] = frame;
        let fine = hand.out.size() * f32::from(s.detail.clamp(5, 100)) / 100.0;
        let size = ((w * fine).round().clamp(0.0, 4096.0) as u32, (h * fine).round().clamp(0.0, 4096.0) as u32);
        if size.0 == 0 || size.1 == 0 {
            return;
        }
        self.studio.used.push(id);
        let time = self.shader_time(s.fps);
        let four = |c: [f32; 3]| [c[0], c[1], c[2], 1.0];
        let ground = around.ground();
        let pointer = self.studio.pointer.zip(hand.out.inverse()).map_or([-1.0, -1.0], |((px, py), back)| {
            let (px, py) = back.apply(px as f32, py as f32);
            [px - x, py - y]
        });
        // `EnvRaw` in `engine/author.metal`.
        let mut u: Vec<f32> = vec![w, h, time * s.speed.v(), fine, pointer[0], pointer[1], f32::from(u8::from(luma(ground) > 0.5)), 0.0];
        let face = |k: HlKind| around.face(k.face_id());
        for c in [ground, around.face(ink::TEXT), around.face(ink::ACCENT), face(HlKind::Function), face(HlKind::String), face(HlKind::Keyword)] {
            u.extend(four(c));
        }
        u.extend((0..16).map(|i| s.args.get(i).map_or(0.0, paint::Num::v)));
        u.extend((0..8).flat_map(|i| s.inks.get(i).map_or([0.0; 4], paint::Ink::v)));
        // A frame that somebody else asked for shows the same moment of it, and is
        // drawn from what is there.
        let given = u.iter().fold(id ^ pack(size.0 as i32, size.1 as i32), |h, n| (h ^ u64::from(n.to_bits())).wrapping_mul(0x0000_0100_0000_01b3));
        let same = |p: &Plate| p.given == given;
        let old = |p: &Plate| !p.used && (p.program, p.size) == (id, size);
        let i = match self.studio.plates.iter().position(same) {
            Some(i) => i,
            None => {
                let i = match self.studio.plates.iter().position(old) {
                    Some(i) => i,
                    None => {
                        let Some(tex) = self.textures.sheet(size.0, size.1) else { return };
                        self.studio.plates.push(Plate { program: id, given, size, tex, used: false });
                        self.studio.plates.len() - 1
                    }
                };
                self.studio.plates[i].given = given;
                self.canvas.run_on(&self.studio.plates[i].tex, Program { id, uniforms: u });
                i
            }
        };
        self.canvas.note(given);
        let Renderer { studio, canvas, .. } = self;
        studio.plates[i].used = true;
        let form = match geo {
            Geo::Box(at, radii) => Form::full(*at, *radii),
            Geo::Notch(at, hole, r) => Form::Inset { at: *at, radii: [0.0; 4], hole: *hole, hole_radii: [*r; 4], blur: 0.0 },
            Geo::Path(..) | Geo::Text(_) => return,
        };
        let fill = Fill::Picture { tex: &studio.plates[i].tex, at: frame, tile: false, alpha: 1.0 };
        canvas.stamp(&Stamp { form, fill, out: hand.out, alpha: hand.alpha });
        self.draws += 1;
    }

    /// What time a shader is to show, and another frame when it will be the next.
    fn shader_time(&mut self, fps: u8) -> f32 {
        if fps == 0 || self.still() || !self.canvas.can_be_seen() {
            return AT_REST;
        }
        let step = 1.0 / f32::from(fps.min(120));
        let n = (self.studio.clock / step).floor();
        let awake = self.motions.now().duration_since(self.studio.stirred.0) < AWAKE;
        if awake && self.canvas.is_watched() {
            self.again(Some(((n + 1.0) * step - self.studio.clock) * 1000.0));
        }
        n * step
    }

    // --- behind the text ------------------------------------------------------

    /// What a drawing is behind the text in this frame, if it is one: the author's
    /// paint, or the shader the look names. Nothing where the graphics card that
    /// would run it is not there, and `backdrop.rs` draws what stands in for it.
    pub(crate) fn ground_paint(&mut self, editor: &Editor) -> Option<(Arc<Paint>, Around<'static>)> {
        let look = self.look;
        let paint = match look.backdrop {
            Backdrop::Paint => {
                let paint = editor.backdrop_paint.clone()?;
                // It is drawn in places that have no editor to ask for a picture.
                if let Paint::Image { image: id, .. } = &*paint {
                    let image = editor.image(*id)?;
                    let Renderer { images, textures, .. } = self;
                    images.entry(*id).or_insert_with(|| image_texture(textures, image));
                }
                paint
            }
            word if look.backdrop_strength > 0 => {
                let (name, _) = word.shader()?;
                let file = font::runtime_dir().join("shaders").join(format!("{name}.metal"));
                let source = Source::File(file.to_string_lossy().into());
                self.shader(&source)?;
                // Only the last two have anything sharp in them.
                let (fps, detail) = match word {
                    Backdrop::Aurora | Backdrop::Haze => (20, 40),
                    Backdrop::Water => (24, 60),
                    Backdrop::Stars => (12, 100),
                    Backdrop::Crt => (24, 100),
                    _ => (10, 100),
                };
                Arc::new(Paint::Shader(Shader {
                    source,
                    args: vec![(look.backdrop_strength as f32 / 100.0).into()],
                    inks: Vec::new(),
                    fps,
                    speed: 1.into(),
                    detail,
                    fallback: Box::default(),
                }))
            }
            _ => return None,
        };
        let around = Around::new(editor).kept();
        let live = self.now(&*paint, None, u64::MAX, None, &around);
        Some((Arc::new(live), around))
    }

    /// Draw the part of `sheet` that is in `at` of what [`Renderer::ground_paint`]
    /// answered.
    pub(crate) fn draw_ground_paint(&mut self, at: Area, sheet: Area, paint: &Paint, around: &Around) {
        let page = rgb(around.ground());
        self.within(at, |r| {
            r.fill(at.x, at.y, at.w, at.h, page);
            let (hand, frame) = r.over_sheet(sheet);
            r.fill_with(&Geo::Box(frame, [0.0; 4]), paint, frame, hand, around);
        });
    }

    /// The same, where a round corner of radius `r` leaves a square of the ground to
    /// be seen: [`Renderer::notch`].
    pub(crate) fn notch_ground_paint(&mut self, (x, y): (i32, i32), r: i32, (h, v): (i32, i32), sheet: Area, paint: &Paint, around: &Around) {
        self.notch(x, y, r, (h, v), rgb(around.ground()));
        let (hand, frame) = self.over_sheet(sheet);
        let k = self.density;
        let (x, y, r) = ((x - sheet.x) as f32 / k, (y - sheet.y) as f32 / k, r as f32 / k);
        let geo = Geo::Notch([x, y, r, r], [x - h as f32 * r, y - v as f32 * r, 2.0 * r, 2.0 * r], r);
        self.fill_with(&geo, paint, frame, hand, around);
    }

    /// Points from the corner of a sheet, and how many of them it is.
    fn over_sheet(&self, sheet: Area) -> (Hand, [f32; 4]) {
        let k = self.density;
        let out = Affine::shift(sheet.x as f32, sheet.y as f32).then_inside(Affine::scale(k));
        (Hand { out, alpha: self.alpha }, [0.0, 0.0, sheet.w as f32 / k, sheet.h as f32 / k])
    }

    /// The program a source compiles to, or nothing on a machine that has no card or
    /// for a source that is wrong, which is said once.
    fn shader(&mut self, source: &Source) -> Option<u64> {
        if !self.canvas.has_card() {
            return None;
        }
        let s = &mut self.studio;
        let (id, text, name) = match source {
            Source::Text(t) => (hashed(t), t.clone(), None),
            Source::File(path) => {
                let now = Instant::now();
                let stale = s.files.get(path).is_none_or(|f| now.duration_since(f.looked) > Duration::from_secs(1));
                if stale {
                    let changed = std::fs::metadata(&**path).and_then(|m| m.modified()).ok();
                    let same = s.files.get_mut(path).filter(|f| f.changed == changed).map(|f| f.looked = now);
                    if same.is_none() {
                        match std::fs::read_to_string(&**path) {
                            Ok(t) => {
                                let f = File { id: hashed(&t), text: t.into(), changed, looked: now };
                                s.files.insert(path.clone(), f);
                            }
                            Err(e) => {
                                let key = hashed(path);
                                if s.broken.insert(key, String::new()).is_none() {
                                    s.troubles.push(format!("shader {path}: {e}"));
                                }
                                return None;
                            }
                        }
                    }
                }
                let f = s.files.get(path)?;
                (f.id, f.text.clone(), Some(path))
            }
        };
        if s.broken.contains_key(&id) {
            return None;
        }
        if let Err(e) = self.canvas.compile(id, &text) {
            let name = name.map_or("shader".to_string(), |p| p.rsplit('/').next().unwrap_or(p).to_string());
            self.studio.troubles.push(format!("{name}: {}", first_error(&e)));
            self.studio.broken.insert(id, e);
            return None;
        }
        Some(id)
    }
}

/// The second at which a shader is shown that is not to move: not its first, which
/// for many is a blank.
const AT_REST: f32 = 12.0;

/// How long a shader goes on after the last thing that happened in the editor. A
/// picture that moves behind a page nobody is reading is a warm lap for nothing.
const AWAKE: Duration = Duration::from_secs(90);

/// Everywhere.
const FULL: Area = Area { x: -100_000, y: -100_000, w: 200_000, h: 200_000 };

fn hashed(s: &str) -> u64 {
    s.bytes().fold(FNV_SEED, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)) | 1
}

/// The first thing a compiler complains of, with its line in the author's text.
fn first_error(said: &str) -> String {
    let line = said.lines().find(|l| l.contains("error:")).unwrap_or_else(|| said.lines().next().unwrap_or("will not compile"));
    // `program_source:12:5: error: use of undeclared identifier 'x'`
    match line.find("error:") {
        Some(at) => {
            let place: Vec<&str> = line[..at].trim_end_matches([' ', ':']).rsplit(':').take(2).collect();
            match place[..] {
                [_, line_no] if line_no.trim().parse::<u32>().is_ok() => format!("line {}: {}", line_no.trim(), line[at + 6..].trim()),
                _ => line[at + 6..].trim().to_string(),
            }
        }
        None => line.trim().to_string(),
    }
}

fn grown([x, y, w, h]: [f32; 4], by: f32) -> [f32; 4] {
    [x - by, y - by, w + 2.0 * by, h + 2.0 * by]
}

/// A shape that is a box with round corners, which a circle is as well.
fn plain(s: &Shape) -> Option<([f32; 4], [f32; 4])> {
    match s {
        Shape::Rect { x, y, w, h, radii } => Some(([x.v(), y.v(), w.v().max(0.0), h.v().max(0.0)], radii.each_ref().map(paint::Num::v))),
        Shape::Ellipse { cx, cy, rx, ry } if rx.v() == ry.v() => {
            let r = rx.v().max(0.0);
            Some(([cx.v() - r, cy.v() - r, 2.0 * r, 2.0 * r], [r; 4]))
        }
        _ => None,
    }
}

fn solid(p: &Paint) -> bool {
    matches!(p, Paint::Solid(i) if i.v()[3] >= 1.0)
}

/// All of the line is drawn.
fn whole(s: &paint::Stroke) -> bool {
    s.trim[0].v() <= 0.0 && s.trim[1].v() >= 1.0
}

fn blur_of(filters: &[Filter]) -> f32 {
    // One after another is one as wide as the two together, as normal curves go.
    let sum: f32 = filters.iter().map(|f| if let Filter::Blur(n) = f { n.v() * n.v() } else { 0.0 }).sum();
    sum.sqrt()
}

/// About what colour something painted with this is: what the words on it are read
/// against. Nothing for a picture, which is every colour.
fn mean(p: &Paint) -> Option<[f32; 4]> {
    match p {
        Paint::Solid(ink) => Some(ink.v()),
        Paint::Linear { stops, .. } | Paint::Radial { stops, .. } | Paint::Conic { stops, .. } => {
            let n = stops.len().max(1) as f32;
            Some(stops.iter().fold([0.0; 4], |sum, s| {
                let c = s.ink.v();
                std::array::from_fn(|i| sum[i] + c[i] / n)
            }))
        }
        Paint::Image { .. } | Paint::Shader(_) => None,
    }
}

fn recoloured(filters: &[Filter]) -> Option<[f32; 20]> {
    filters.iter().any(|f| !matches!(f, Filter::Blur(_))).then(|| colour_matrix(filters))
}

fn frame_of(prints: &[Print]) -> [f32; 4] {
    let mut all: Option<[f32; 4]> = None;
    for p in prints {
        all = Some(all.map_or(p.at, |a| united(a, p.at)));
    }
    all.unwrap_or_default()
}

fn united(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
}

/// The box a thing is turned and filled by.
fn bounds(kind: &Kind) -> [f32; 4] {
    match kind {
        Kind::Shape(s) => s.bounds(),
        Kind::Image { x, y, w, h, .. } => [x.v(), y.v(), w.v(), h.v()],
        // About where it is written: how wide its words come out takes a font.
        Kind::Text(t) => [t.at[0].v(), t.at[1].v() - t.size.v(), 0.0, t.size.v()],
        Kind::Group(items) => items.iter().map(|i| bounds(&i.kind)).reduce(united).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shader_that_is_wrong_says_which_line() {
        let said = "Creating MTLLibrary failed: Error Domain=MTLLibraryErrorDomain Code=3 \"program_source:3:12: error: use of undeclared identifier 'colour'\n  return colour;";
        assert_eq!(first_error(said), "line 3: use of undeclared identifier 'colour'");
        assert_eq!(first_error("no device"), "no device");
    }

    #[test]
    fn a_circle_is_a_box_with_round_corners_and_an_ellipse_is_not() {
        let e = |rx: f32, ry: f32| Shape::Ellipse { cx: 5.into(), cy: 5.into(), rx: rx.into(), ry: ry.into() };
        assert_eq!(plain(&e(4.0, 4.0)), Some(([1.0, 1.0, 8.0, 8.0], [4.0; 4])));
        assert_eq!(plain(&e(4.0, 3.0)), None);
    }

    #[test]
    fn two_blurs_are_one_and_the_rest_is_a_matrix() {
        assert_eq!(blur_of(&[Filter::Blur(3.into()), Filter::Hue(9.into()), Filter::Blur(4.into())]), 5.0);
        assert!(recoloured(&[Filter::Blur(3.into())]).is_none());
        assert!(recoloured(&[Filter::Hue(9.into())]).is_some());
    }
}

//! What the chrome is drawn with: lengths in points, the editor's own words in
//! its own face, surfaces with the shape and the shadow the look asks for, and
//! the clock that lets things come and go instead of appearing.
//!
//! Everything a panel, a tab or a strip needs in order to look the way a theme
//! says is here, so that none of them reads [`Look`] for a radius or a shadow of
//! its own, and a theme that changes one of those changes all of them.

use super::*;
use engine::{Fill, Form, Stamp, FAR};
use std::time::{Duration, Instant};
use zemacs_paint::Affine;

/// How the editor's own words are set. [`Ui::body`] unless there is a reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ui {
    /// Percent of `ui-size`: one of [`UI_STEPS`].
    pub pct: i32,
    pub bold: bool,
    pub italic: bool,
}

/// `n` points in pixels, at `density` of them to a point: [`Renderer::pt`], for
/// arithmetic that is tested without a window.
pub(crate) fn points(n: i32, density: f32) -> i32 {
    let px = (n as f32 * density).round() as i32;
    if n != 0 && px == 0 { n.signum() } else { px }
}

/// The sizes chrome comes in: a caption, a label, a heading. Closed, because the
/// face cache's bound counts them.
pub(crate) const UI_STEPS: [i32; 3] = [88, 100, 120];

impl Ui {
    pub(crate) const fn body() -> Self {
        Ui { pct: 100, bold: false, italic: false }
    }
    /// Beside the thing it is about: a key's name, a count, a path.
    pub(crate) const fn small() -> Self {
        Ui { pct: 88, bold: false, italic: false }
    }
    pub(crate) const fn title() -> Self {
        Ui { pct: 120, bold: true, italic: false }
    }
    pub(crate) const fn bold(self) -> Self {
        Ui { bold: true, ..self }
    }
    pub(crate) const fn italic(self) -> Self {
        Ui { italic: true, ..self }
    }
}

impl Renderer {
    // --- lengths ----------------------------------------------------------

    /// `n` points in the pixels of the display this window is on. Never nothing
    /// when `n` is something: a hairline is a pixel wherever it is.
    pub(crate) fn pt(&self, n: i32) -> i32 {
        points(n, self.density)
    }

    /// `n` points of padding, more or less of it as the density says.
    pub(crate) fn air(&self, n: i32) -> i32 {
        self.pt(self.look.air(n))
    }

    /// The look's corner radius, in pixels.
    pub(crate) fn radius(&self) -> i32 {
        self.pt(self.look.radius)
    }

    /// The radius of something `inset` pixels inside a panel, so that the two
    /// curves have one centre. A row's highlight in a list, a button in a bar.
    pub(crate) fn radius_in(&self, inset: i32) -> i32 {
        match self.radius() {
            0 => 0,
            r => (r - inset).max(self.pt(2)),
        }
    }

    // --- words ------------------------------------------------------------

    fn ui_key(&self, ui: Ui) -> FaceKey {
        let pct = (self.look.ui_size * ui.pct / 100) as u16;
        self.cut_key(Cut { pct, bold: ui.bold, italic: ui.italic, family: Family::Ui })
    }

    /// Open every face the chrome is set in, so that measuring a word, which is
    /// asked of `&self`, finds the font it will be drawn in. Free once they are.
    pub(crate) fn open_ui_faces(&mut self) {
        for pct in UI_STEPS {
            for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
                let key = self.ui_key(Ui { pct, bold, italic });
                for key in [key, key.mono()] {
                    if self.body_face(key).is_none() && !self.faces.contains_key(&key) {
                        let file = face_file(key, &self.font_path, self.prose_path.as_deref(), self.ui_path.as_deref());
                        cached_face(&mut self.faces, file, key);
                    }
                }
            }
        }
    }

    /// The height of a line of the editor's own words: the font's, so a row that
    /// wants air round it adds [`Renderer::air`].
    pub(crate) fn ui_h(&self, ui: Ui) -> i32 {
        let key = self.ui_key(ui);
        self.face_font(key).map_or_else(|| self.line_h * self.look.ui_size * ui.pct / 10_000, |f| f.line_spacing()).max(1)
    }

    /// How far below the top of a line of it its baseline is.
    pub(crate) fn ui_ascent(&self, ui: Ui) -> i32 {
        self.face_font(self.ui_key(ui)).map_or(self.ascent, Font::ascent)
    }

    /// How wide `s` is drawn by [`Renderer::ui_text`].
    pub(crate) fn ui_w(&self, s: &str, ui: Ui) -> i32 {
        self.ui_advance(s, ui).ceil() as i32
    }

    fn ui_advance(&self, s: &str, ui: Ui) -> f32 {
        let key = self.ui_key(ui);
        let mut w = 0.0;
        let mut rest = s;
        while let Some((face, part)) = stretch(rest, |c| self.glyph_face(key, c)) {
            rest = &rest[part.len()..];
            w += advance_in(self.face(face), face.proportional(), self.cell_w, part, 100);
        }
        w
    }

    /// [`Renderer::ui_text`] for a number that counts, a character at a time, from
    /// `x`. A word is a texture made once and kept, and `1204:17` would be a new one
    /// at every step of the cursor.
    pub(crate) fn ui_count(&mut self, s: &str, x: i32, y: i32, color: Color, ui: Ui) {
        let (mut pen, mut buf) = (x as f32, [0u8; 4]);
        for c in s.chars() {
            let c = c.encode_utf8(&mut buf);
            self.ui_text(c, pen.round() as i32, y, color, ui);
            pen += self.ui_advance(c, ui);
        }
    }

    /// How wide that is.
    pub(crate) fn ui_count_w(&self, s: &str, ui: Ui) -> i32 {
        let mut buf = [0u8; 4];
        s.chars().map(|c| self.ui_advance(c.encode_utf8(&mut buf), ui)).sum::<f32>().ceil() as i32
    }

    /// `s` in the editor's own face, its line's top at `y`. Answers the x after it.
    pub(crate) fn ui_text(&mut self, s: &str, x: i32, y: i32, color: Color, ui: Ui) -> i32 {
        let key = self.ui_key(ui);
        let ascent = self.face_font(key).map_or(0, Font::ascent);
        let mut pen = x as f32;
        let mut rest = s;
        while let Some((face, part)) = stretch(rest, |c| self.glyph_face(key, c)) {
            rest = &rest[part.len()..];
            // A character another face lends stands on this one's baseline.
            let top = y + ascent - if face == key { ascent } else { self.face_font(face).map_or(ascent, Font::ascent) };
            let w = advance_in(self.face(face), face.proportional(), self.cell_w, part, 100);
            if part.starts_with(char::is_whitespace) {
                // Nothing to draw.
            } else if face.proportional() {
                self.draw_word(part, pen.round() as i32, top, color, face);
            } else {
                let mut at = pen;
                for c in part.chars() {
                    self.draw_glyph_in(c, at.round() as i32, top, color, face);
                    let mut buf = [0u8; 4];
                    at += advance_in(self.face(face), false, self.cell_w, c.encode_utf8(&mut buf), 100);
                }
            }
            pen += w;
        }
        pen.ceil() as i32
    }

    /// [`Renderer::ui_text`], with `x` where it should end.
    pub(crate) fn ui_right(&mut self, s: &str, x: i32, y: i32, color: Color, ui: Ui) -> i32 {
        let from = x - self.ui_w(s, ui);
        self.ui_text(s, from, y, color, ui);
        from
    }

    /// As much of `s` as fits in `w` pixels, with an ellipsis where the rest was.
    pub(crate) fn ui_fit(&self, s: &str, w: i32, ui: Ui) -> String {
        if self.ui_w(s, ui) <= w {
            return s.to_string();
        }
        let ends: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
        // The longest start that fits, by halving: a width is not free, and a path
        // is a hundred characters.
        let fits = |n: usize| self.ui_w(&format!("{}…", s[..ends[n]].trim_end()), ui) <= w;
        let (mut lo, mut hi) = (0, ends.len());
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if fits(mid) { lo = mid } else { hi = mid }
        }
        if lo == 0 { String::new() } else { format!("{}…", s[..ends[lo]].trim_end()) }
    }

    // --- what somebody typed, and keys ------------------------------------

    /// The coding font at a size of the editor's own words, for what somebody has
    /// typed into a piece of chrome. Its cell, its row, and [`Renderer::code_text`],
    /// which keeps to them.
    pub(crate) fn code_cell(&self, ui: Ui) -> i32 {
        advance_in(self.face(self.ui_key(ui).mono()), false, self.cell_w, "0", 100) as i32
    }

    pub(crate) fn code_h(&self, ui: Ui) -> i32 {
        self.face_font(self.ui_key(ui).mono()).map_or_else(|| self.ui_h(ui), |f| f.line_spacing().max(1))
    }

    pub(crate) fn code_text(&mut self, s: &str, x: i32, y: i32, color: Color, ui: Ui) -> i32 {
        let (key, cell) = (self.ui_key(ui).mono(), self.code_cell(ui));
        let mut x = x;
        for c in s.chars() {
            self.draw_glyph_in(c, x, y, color, key);
            x += char_cells(c) as i32 * cell;
        }
        x
    }

    // --- surfaces ---------------------------------------------------------

    /// The shadow the look gives a panel at `a`, drawn before the panel is.
    ///
    /// `lift` is how far off the page it is, in points: 4 for a tooltip, 8 for a
    /// menu, 16 for a palette that everything waits for.
    pub(crate) fn cast(&mut self, a: Area, radius: i32, lift: i32) {
        self.cast_round(a, radius, lift, false);
    }

    /// The same, and with `clear` only outside the panel, which is then one that can
    /// be seen through.
    pub(crate) fn cast_round(&mut self, a: Area, radius: i32, lift: i32, clear: bool) {
        if a.w <= 0 || a.h <= 0 {
            return;
        }
        for s in self.shadows(lift) {
            let at = Area { x: a.x + s.dx, y: a.y + s.dy, ..a };
            if clear {
                let color = self.tint(s.color);
                let rect = |a: Area| [a.x, a.y, a.w, a.h].map(|v| v as f32);
                let radii = [radius.max(0) as f32; 4];
                let form = Form::Shadow { over: Some((rect(a), radii)), at: rect(at), radii, blur: (s.blur as f32 / 2.0).max(0.25) };
                self.canvas.stamp(&Stamp { form, fill: Fill::Ink(ink(color)), out: Affine::ID, alpha: 1.0 });
                self.draws += 1;
                self.mark([TAG_BLUR, pack(at.x, at.y), pack(a.w, a.h), bits(color) ^ pack(radius, -s.blur - 1).rotate_left(17)]);
                continue;
            }
            match s.blur {
                0 => self.fill_rounded(at.x, at.y, at.w, at.h, radius, s.color),
                blur => self.blurred(at, radius, blur, s.color),
            }
        }
    }

    /// The shadows [`Renderer::cast`] draws, the one underneath first.
    pub(crate) fn shadows(&self, lift: i32) -> Vec<Shadow> {
        use zemacs_core::look::ShadowStyle as S;
        let strength = self.look.shadow;
        if strength == 0 {
            return Vec::new();
        }
        let of = |c: Color, a: i32| Color::RGBA(c.r, c.g, c.b, (a * strength / 50).min(255) as u8);
        match self.look.shadow_style {
            S::Hard => {
                let d = self.pt((lift / 3).clamp(2, 5));
                let ink = self.shade;
                let color = Color::RGBA(ink.r, ink.g, ink.b, (strength * 255 / 100) as u8);
                vec![Shadow { dx: d, dy: d, blur: 0, color }]
            }
            // Two, as every design system has it: a wide faint one for the
            // height, and a tight one that keeps the edge sharp.
            S::Soft => vec![
                Shadow { dx: 0, dy: self.pt(lift / 2), blur: self.pt(lift * 3 / 2).max(1), color: of(self.shade, 70) },
                Shadow { dx: 0, dy: self.pt(1), blur: self.pt(2), color: of(self.shade, 50) },
            ],
            S::Glow => vec![
                Shadow { dx: 0, dy: 0, blur: self.pt(lift * 3 / 2).max(1), color: of(self.glow, 60) },
                Shadow { dx: 0, dy: 0, blur: self.pt(3), color: of(self.glow, 80) },
            ],
        }
    }

    /// A panel: its shadow, its line and its ground.
    pub(crate) fn surface(&mut self, a: Area, fill: Color, line: Color, lift: i32) {
        let r = self.radius().min(a.w / 2).min(a.h / 2);
        self.cast(a, r, lift);
        self.framed(a, r, fill, line);
    }

    /// `fill` inside a line of the look's width, and no shadow.
    pub(crate) fn framed(&mut self, a: Area, r: i32, fill: Color, line: Color) {
        let b = self.pt(self.look.border);
        if b == 0 {
            return self.fill_rounded(a.x, a.y, a.w, a.h, r, fill);
        }
        if self.bevelled() {
            // The two tones are of the ground, and on a page as light as it is the lit
            // one is not there to be seen. So the line is outside them, as it was round
            // a workstation's windows.
            let n = self.pt(1);
            self.fill_rounded(a.x, a.y, a.w, a.h, r, line);
            let a = Area { x: a.x + n, y: a.y + n, w: a.w - 2 * n, h: a.h - 2 * n };
            return self.relief(a, (r - n).max(0), b, fill);
        }
        // The ground stops half way under a solid line: at the outer edge both are
        // only partly there, and the ground would show round the line as a hair.
        let half = if line.a == 255 { b as f32 / 2.0 } else { 0.0 };
        self.boxed(a, r, (-FAR, -half), fill);
        self.boxed(a, r, (-b as f32, 0.0), line);
    }

    /// Whether the look has the edges of an old workstation's buttons for its lines.
    pub(crate) fn bevelled(&self) -> bool {
        self.look.border_style == zemacs_core::look::BorderStyle::Bevel
    }

    /// `fill` between a lit edge and a dark one `n` pixels wide: standing out of the
    /// page, or sunk into it where `n` is less than nothing, which is how Emacs has a
    /// `:box`. The tones are those of the modeline's.
    pub(crate) fn relief(&mut self, a: Area, r: i32, n: i32, fill: Color) {
        let n = bevel_width(a, n) * n.signum();
        if n == 0 || r == 0 {
            self.fill_rounded(a.x, a.y, a.w, a.h, r, fill);
            return self.relief_edges(a, n, fill);
        }
        // Round, it is three boxes: the far edge, the near one short of it on two
        // sides, and the ground on both.
        let (lit, dark) = tones_of(fill);
        let (near, far) = if n > 0 { (lit, dark) } else { (dark, lit) };
        let n = n.abs();
        self.fill_rounded(a.x, a.y, a.w, a.h, r, far);
        self.fill_rounded(a.x, a.y, a.w - n, a.h - n, r, near);
        self.fill_rounded(a.x + n, a.y + n, a.w - 2 * n, a.h - 2 * n, (r - n).max(0), fill);
    }

    /// The two edges alone, of something square that is already there on `ground`. A
    /// staircase where they meet, a pixel to a step.
    pub(crate) fn relief_edges(&mut self, a: Area, n: i32, ground: Color) {
        let (lit, dark) = tones_of(ground);
        let (near, far) = if n > 0 { (lit, dark) } else { (dark, lit) };
        for i in 0..bevel_width(a, n) {
            let (x, y, w, h) = (a.x + i, a.y + i, a.w - 2 * i, a.h - 2 * i);
            self.fill(x, y, w, 1, near);
            self.fill(x, y + 1, 1, h - 1, near);
            self.fill(x + 1, y + h - 1, w - 1, 1, far);
            self.fill(x + w - 1, y + 1, 1, h - 2, far);
        }
    }

    /// The part of a rounded box between two distances from its edge, which are
    /// less than nothing within it.
    pub(crate) fn boxed(&mut self, a: Area, radius: i32, band: (f32, f32), color: Color) {
        let color = self.tint(color);
        if a.w <= 0 || a.h <= 0 || color.a == 0 {
            return;
        }
        let at = [a.x, a.y, a.w, a.h].map(|v| v as f32);
        let form = Form::Box { at, radii: [radius.max(0) as f32; 4], band };
        self.canvas.stamp(&Stamp { form, fill: Fill::Ink(ink(color)), out: Affine::ID, alpha: 1.0 });
        self.draws += 1;
        self.mark([pack(a.x, a.y), pack(a.w, a.h), radius as u64 ^ bits(color).rotate_left(20), pack(band.0.to_bits() as i32, band.1.to_bits() as i32)]);
    }

    /// A rounded box whose edge is spread over `blur` pixels each way.
    ///
    /// Its middle is under the panel that casts it and is left out. Drawn, it was half
    /// the pixels of a frame with a palette up, which a machine drawing without a
    /// graphics card (and every test) pays for.
    pub(crate) fn blurred(&mut self, a: Area, radius: i32, blur: i32, color: Color) {
        let color = self.tint(color);
        if a.w <= 0 || a.h <= 0 || color.a == 0 {
            return;
        }
        let at = [a.x, a.y, a.w, a.h].map(|v| v as f32);
        let deep = (radius.max(0) + blur.max(1)) as f32;
        let middle = [at[0] + deep, at[1] + deep, at[2] - 2.0 * deep, at[3] - 2.0 * deep];
        let over = (middle[2] > 0.0 && middle[3] > 0.0).then_some((middle, [0.0; 4]));
        let form = Form::Shadow { over, at, radii: [radius.max(0) as f32; 4], blur: blur.max(1) as f32 / 2.0 };
        self.canvas.stamp(&Stamp { form, fill: Fill::Ink(ink(color)), out: Affine::ID, alpha: 1.0 });
        self.draws += 1;
        self.mark([TAG_BLUR, pack(a.x, a.y), pack(a.w, a.h), bits(color) ^ pack(radius, blur).rotate_left(17)]);
    }

    /// `color` as faint as the thing being drawn is: see [`Renderer::faded`].
    pub(crate) fn tint(&self, color: Color) -> Color {
        match self.alpha {
            a if a >= 1.0 => color,
            a => Color { a: (f32::from(color.a) * a.max(0.0)).round() as u8, ..color },
        }
    }

    /// Everything `draw` draws, at `alpha` of itself. This is how a panel fades in.
    pub(crate) fn faded<T>(&mut self, alpha: f32, draw: impl FnOnce(&mut Self) -> T) -> T {
        let was = self.alpha;
        self.alpha = was * alpha.clamp(0.0, 1.0);
        let answer = draw(self);
        self.alpha = was;
        answer
    }

    // --- motion -----------------------------------------------------------

    /// Where `what` has got to on its way to `to`, in this frame. It starts there
    /// the first time it is asked about, and a new `to` sets out from wherever the
    /// last one had got to. A frame in which nobody asks forgets it.
    pub(crate) fn toward(&mut self, what: Moving, to: f32) -> f32 {
        let (ms, curve) = pace(self.look.motion);
        self.motions.step(what, to, None, ms, curve)
    }

    /// [`Renderer::toward`] in `ms` milliseconds, whatever pace the look has.
    pub(crate) fn toward_in(&mut self, what: Moving, to: f32, ms: u32) -> f32 {
        let (_, curve) = pace(self.look.motion);
        self.motions.step(what, to, None, ms, curve)
    }

    /// How far `what` has come on, from 0 in the first frame it is drawn in to 1.
    /// A springy look goes a little past 1 before it settles.
    pub(crate) fn entrance(&mut self, what: Moving) -> f32 {
        let (ms, curve) = pace(self.look.motion);
        self.motions.step(what, 1.0, Some(0.0), ms, curve)
    }

    /// Draw a frame no later than this much from now, though nothing changes: the
    /// other half of a blink, the end of a scroll bar's stay.
    pub(crate) fn wake_in(&mut self, wait: Duration) {
        let at = self.motions.now + wait;
        self.motions.wake = Some(self.motions.wake.map_or(at, |w| w.min(at)));
    }

    /// When a frame is due that nothing in the editor will ask for.
    pub fn due(&self) -> Option<Instant> {
        self.motions.wake
    }
}

/// One of the shadows of a box: how far right and down of it, how far its edge is
/// spread each way, which is not at all for a hard one, and what it is drawn in.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shadow {
    pub dx: i32,
    pub dy: i32,
    pub blur: i32,
    pub color: Color,
}

/// What is moving. One kind each, and a number to tell two of a kind apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Moving {
    /// A floating panel coming up, by which one it is.
    Panel(&'static str),
    /// The highlight of a list, going from row to row.
    Row(&'static str),
    /// The chosen row of a dashboard: in which window, and whether across or down.
    Chosen(usize, bool),
    /// The cursor of a window: which, and which of its four numbers.
    Cursor(usize, u8),
    /// A scroll bar, by its window and which one there.
    Bar(crate::BarId),
    /// A tab's place, by its buffer, and the mark under the current one.
    Tab(u64),
    TabMark(u8),
    /// Something under the pointer.
    Hover(&'static str, u64),
    /// A message on the modeline, by what it says.
    Message(u64),
}

/// A colour as the engine has them.
pub(crate) fn ink(c: Color) -> zemacs_paint::Rgba {
    [c.r, c.g, c.b, c.a].map(|b| f32::from(b) / 255.0)
}

type Curve = fn(f32) -> f32;

/// How long things take under a look's motion, and how they get there.
fn pace(m: zemacs_core::look::Motion) -> (u32, Curve) {
    use zemacs_core::look::Motion as M;
    match m {
        M::None => (0, |t| t),
        M::Quick => (90, ease_out),
        M::Smooth => (170, ease_out),
        M::Springy => (320, spring),
    }
}

/// Fast away and gently in, which is how a thing arrives.
fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(4)
}

/// Past the mark by about a twentieth, once, and back to it.
fn spring(t: f32) -> f32 {
    1.0 - (-6.0 * t).exp() * (7.5 * t).cos() * (1.0 - t)
}

struct Tween {
    from: f32,
    to: f32,
    start: Instant,
    ms: u32,
    /// The frame it was last asked about in.
    seen: u64,
    done: bool,
}

pub(crate) struct Motions {
    all: HashMap<Moving, Tween>,
    frame: u64,
    now: Instant,
    pub(crate) wake: Option<Instant>,
}

impl Motions {
    pub(crate) fn new() -> Self {
        Motions { all: HashMap::new(), frame: 0, now: Instant::now(), wake: None }
    }

    /// One time for the whole frame, so that two things that set out together
    /// arrive together.
    pub(crate) fn begin(&mut self, now: Instant) {
        (self.now, self.wake) = (now, None);
        self.frame += 1;
    }

    /// Forget what was not drawn.
    pub(crate) fn end(&mut self) {
        let frame = self.frame;
        self.all.retain(|_, t| t.seen == frame);
    }

    pub(crate) fn now(&self) -> Instant {
        self.now
    }

    fn step(&mut self, what: Moving, to: f32, from: Option<f32>, ms: u32, curve: Curve) -> f32 {
        let (now, frame) = (self.now, self.frame);
        let t = self.all.entry(what).or_insert_with(|| {
            let from = from.unwrap_or(to);
            Tween { from, to, start: now, ms, seen: frame, done: from == to }
        });
        t.seen = frame;
        if t.to != to {
            let at = t.at(now, curve);
            (t.from, t.to, t.start, t.ms, t.done) = (at, to, now, ms, false);
        }
        t.at(now, curve)
    }

    pub(crate) fn moving(&self) -> bool {
        self.all.values().any(|t| !t.done)
    }

    /// Everything where it was going, for a picture of the editor at rest.
    pub(crate) fn settle(&mut self) {
        self.all.values_mut().for_each(|t| (t.from, t.done) = (t.to, true));
    }
}

impl Tween {
    fn at(&mut self, now: Instant, curve: Curve) -> f32 {
        if self.done || self.ms == 0 {
            self.done = true;
            return self.to;
        }
        let t = now.duration_since(self.start).as_secs_f32() * 1000.0 / self.ms as f32;
        if t >= 1.0 {
            self.done = true;
            return self.to;
        }
        self.from + (self.to - self.from) * curve(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_moves_from_where_it_had_got_to_and_stops_there() {
        let mut m = Motions::new();
        let t0 = m.now;
        let at = |m: &mut Motions, ms: u64, to: f32| {
            m.begin(t0 + Duration::from_millis(ms));
            let v = m.step(Moving::Tab(1), to, None, 100, ease_out);
            m.end();
            v
        };
        assert_eq!(at(&mut m, 0, 10.0), 10.0, "starts where it is first asked for");
        assert!(!m.moving());
        assert_eq!(at(&mut m, 10, 20.0), 10.0, "and sets out from there");
        let half = at(&mut m, 60, 20.0);
        assert!(half > 15.0 && half < 20.0);
        assert!(m.moving());
        assert_eq!(at(&mut m, 60, 0.0), half, "turned back on the way");
        assert_eq!(at(&mut m, 200, 0.0), 0.0);
        assert!(!m.moving());
        m.begin(t0);
        m.end();
        assert!(m.all.is_empty(), "not drawn, so forgotten");
    }

    #[test]
    fn every_curve_starts_at_nothing_and_ends_on_the_mark() {
        for curve in [ease_out as Curve, spring] {
            assert!(curve(0.0).abs() < 0.001);
            assert!((curve(1.0) - 1.0).abs() < 0.001);
        }
        assert!((0..100).any(|i| spring(i as f32 / 100.0) > 1.01), "a spring goes past");
    }
}

/// The edge of something this colour that faces the light, and the one that does not.
fn tones_of(ground: Color) -> (Color, Color) {
    let c = [ground.r, ground.g, ground.b].map(|v| f32::from(v) / 255.0);
    let like = |c: Color| Color { a: ground.a, ..c };
    (like(rgb(highlight_shade(c))), like(rgb(shadow_shade(c))))
}

//! What a frame's windows stand on and are told apart by: the ground behind them, the
//! rounded card each is when the look puts a gap between them, the line between two
//! that touch, and the bar and buttons of one that floats.
//!
//! What a window shows is painted square, by code that knows nothing of any of this,
//! so a card's corners are taken off afterwards: the ground is painted back over
//! them, and what of the card's shadow falls there. See [`Renderer::round_off`].

use super::*;
use zemacs_core::frame::{Button, Frame, Side, BUTTONS};

/// A shape as a white texture with its coverage in the alpha, which takes any colour
/// when it is drawn: what `corner_texture` is, for the other few that chrome needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Stamp {
    /// The pictures on buttons, by how many pixels across.
    Cross(i32),
    Window(i32),
    Windows(i32),
    Docked(i32),
    /// The four corners of a box of radius `.0`, a quarter each.
    Inside(i32),
    /// What is outside the curve in them.
    Outside(i32),
    /// The line of `.1` pixels just inside the same curve.
    Arc(i32, i32),
    /// The part of a shadow in the same corners, outside the curve: the radius, the
    /// shadow's spread, and how far across and down it is cast.
    Shade(i32, i32, i32, i32),
}

/// How much of a pixel is inside an edge `d` pixels away from its centre.
fn cover(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}

/// How far `(x, y)` is from the segment between `a` and `b`.
fn from_segment((x, y): (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    (x - a.0 - t * dx).hypot(y - a.1 - t * dy)
}

/// How far `(x, y)` is outside a rounded box from `at`, `size` across and down.
fn from_box((x, y): (f32, f32), at: (f32, f32), size: f32, r: f32) -> f32 {
    let half = size / 2.0;
    let e = |v: f32, o: f32| (v - o - half).abs() - (half - r);
    let (ex, ey) = (e(x, at.0), e(y, at.1));
    ex.max(0.0).hypot(ey.max(0.0)) + ex.max(ey).min(0.0) - r
}

impl Stamp {
    /// How many pixels the texture is each way.
    fn side(self) -> i32 {
        match self {
            Stamp::Cross(s) | Stamp::Window(s) | Stamp::Windows(s) | Stamp::Docked(s) => s,
            Stamp::Inside(r) | Stamp::Outside(r) | Stamp::Arc(r, _) | Stamp::Shade(r, ..) => 2 * r,
        }
    }

    /// How much of the pixel centred on `p` is in the shape.
    pub(crate) fn at(self, p: (f32, f32)) -> f32 {
        let s = self.side() as f32;
        // A line on a button: a pixel and a little, and twice that on a display with
        // twice as many.
        let line = (s / 9.0).max(1.0);
        let boxed = |at: (f32, f32), size: f32| from_box(p, at, size, size / 6.0);
        let outline = |at: (f32, f32), size: f32| cover((boxed(at, size) + line / 2.0).abs() - line / 2.0);
        // From the centre the four quarters turn about, which is each one's own.
        let (ex, ey) = ((p.0 - s / 2.0).abs(), (p.1 - s / 2.0).abs());
        let curve = |r: f32| cover(ex.hypot(ey) - r);
        match self {
            Stamp::Cross(_) => {
                let (a, b) = (s * 0.14, s * 0.86);
                let d = from_segment(p, (a, a), (b, b)).min(from_segment(p, (b, a), (a, b)));
                cover(d - line / 2.0)
            }
            Stamp::Window(_) => outline((0.0, 0.0), s),
            Stamp::Windows(_) => {
                let (front, step) = (s * 0.74, s * 0.26);
                let behind = 1.0 - cover(boxed((0.0, step), front) - line / 2.0);
                outline((0.0, step), front).max(outline((step, 0.0), front) * behind)
            }
            Stamp::Docked(_) => {
                let inside = cover(boxed((0.0, 0.0), s));
                outline((0.0, 0.0), s).max(inside * cover(s / 2.0 - p.0))
            }
            Stamp::Inside(r) => curve(r as f32),
            Stamp::Outside(r) => 1.0 - curve(r as f32),
            Stamp::Arc(r, b) => curve(r as f32) - curve((r - b) as f32),
            Stamp::Shade(r, blur, dx, dy) => {
                let r = r as f32;
                // Towards the corner is out, whichever corner, and the shadow has
                // gone right and down.
                let out = |v: f32, half: f32, by: i32| (v - half).abs() - (by as f32) * (v - half).signum();
                let (sx, sy) = (out(p.0, s / 2.0, dx), out(p.1, s / 2.0, dy));
                let d = sx.max(0.0).hypot(sy.max(0.0)) + sx.max(sy).min(0.0) - r;
                (1.0 - curve(r)) * spread(d, blur)
            }
        }
    }

    fn pixels(self) -> Vec<u8> {
        let side = self.side();
        let mut out = vec![255u8; (side * side * 4) as usize];
        for y in 0..side {
            for x in 0..side {
                let a = self.at((x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                out[((y * side + x) * 4 + 3) as usize] = (a * 255.0).round() as u8;
            }
        }
        out
    }
}

/// The ground a frame's cards and tabs stand on: a little darker than the page, or
/// lighter than one with no dark left under it.
pub(crate) fn frame_ground(editor: &Editor) -> [f32; 3] {
    let (page, ink) = (editor.settings.background, editor.settings.foreground);
    match luma(page) {
        l if l < 0.08 => mix(page, ink, 0.07),
        l if l < 0.5 => mix(page, [0.0; 3], 0.26),
        _ => mix(page, ink, 0.07),
    }
}

/// How light a colour looks, from 0 to 1.
pub(crate) fn luma([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

impl Renderer {
    /// Part of a stamp, as it is or a quarter of it, at `(x, y)`.
    pub(crate) fn stamp(&mut self, stamp: Stamp, quarter: Option<(i32, i32)>, x: i32, y: i32, color: Color) {
        let color = self.tint(color);
        let side = stamp.side();
        if side <= 0 || color.a == 0 {
            return;
        }
        let Renderer { stamps, textures, canvas, .. } = self;
        if stamps.len() >= 64 && !stamps.contains_key(&stamp) {
            stamps.clear();
        }
        let made = stamps.entry(stamp).or_insert_with(|| {
            let mut pixels = stamp.pixels();
            let n = side as u32;
            let surface = Surface::from_data(&mut pixels, n, n, n * 4, PixelFormat::ABGR8888).ok()?;
            let mut tex = textures.create_texture_from_surface(&surface).ok()?;
            tex.set_blend_mode(BlendMode::Blend);
            Some(tex)
        });
        let Some(tex) = made else { return };
        tex.set_color_mod(color.r, color.g, color.b);
        tex.set_alpha_mod(color.a);
        let (n, from) = match quarter {
            Some((h, v)) => (side / 2, (h * side / 2, v * side / 2)),
            None => (side, (0, 0)),
        };
        let _ = canvas.copy(tex, Rect::new(from.0, from.1, n as u32, n as u32), Rect::new(x, y, n as u32, n as u32));
        self.draws += 1;
        let (kind, a, b) = match stamp {
            Stamp::Inside(r) => (0, r, 0),
            Stamp::Cross(s) => (1, s, 0),
            Stamp::Window(s) => (2, s, 0),
            Stamp::Windows(s) => (3, s, 0),
            Stamp::Docked(s) => (4, s, 0),
            Stamp::Outside(r) => (5, r, 0),
            Stamp::Arc(r, b) => (6, r, b),
            Stamp::Shade(r, blur, dx, dy) => (7 + (dx as u64) * 16 + (dy as u64) * 4096, r, blur),
        };
        self.mark([TAG_STAMP ^ kind ^ pack(from.0, from.1).rotate_left(40), pack(x, y), pack(a, b), bits(color)]);
    }

    /// `stamp` in each of the corners of `a` that `ends` says, top and bottom.
    fn corners_of(&mut self, a: Area, r: i32, stamp: Stamp, color: Color, ends: (bool, bool)) {
        for (h, v) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            if [ends.0, ends.1][v as usize] {
                self.stamp(stamp, Some((h, v)), a.x + h * (a.w - r), a.y + v * (a.h - r), color);
            }
        }
    }

    /// A line of `b` pixels just inside a rounded box.
    pub(crate) fn outline(&mut self, a: Area, r: i32, b: i32, color: Color) {
        let r = r.min(a.w / 2).min(a.h / 2).max(0);
        if b <= 0 {
            return;
        }
        if r > 0 {
            self.corners_of(a, r, Stamp::Arc(r, b), color, (true, true));
        }
        self.fill(a.x + r, a.y, a.w - 2 * r, b, color);
        self.fill(a.x + r, a.y + a.h - b, a.w - 2 * r, b, color);
        // Between the corners, or between the two lines above where there are none.
        let in_ = r.max(b);
        self.fill(a.x, a.y + in_, b, a.h - 2 * in_, color);
        self.fill(a.x + a.w - b, a.y + in_, b, a.h - 2 * in_, color);
    }

    /// Take the corners off something painted square: `ground` back over them, under
    /// what is there of the shadow `cast` gave the box.
    pub(crate) fn round_off(&mut self, a: Area, r: i32, lift: i32, ground: Color, ends: (bool, bool)) {
        let r = r.min(a.w / 2).min(a.h / 2);
        if r <= 0 {
            return;
        }
        self.corners_of(a, r, Stamp::Outside(r), ground, ends);
        for s in self.shadows(lift) {
            self.corners_of(a, r, Stamp::Shade(r, s.blur, s.dx, s.dy), s.color, ends);
        }
    }

    /// What goes between two panes: the gap, or a hairline.
    pub(crate) fn seam(&self) -> i32 {
        match self.look.pane_gap {
            0 => self.pt(1),
            gap => self.pt(gap),
        }
    }

    /// How tall the bar of a floating window is.
    pub(crate) fn bar_h(&self) -> i32 {
        self.ui_h(Ui::body()) + 2 * self.air(7)
    }

    /// The line round a card, or round a float: a trace of the accent in the one
    /// with the keyboard, when there is another it could be.
    fn card_line(&self, editor: &Editor, active: bool) -> Color {
        let ground = mix(editor.settings.background, editor.settings.foreground, 0.13);
        rgb(match active {
            true => mix(ground, accent(editor), 0.6),
            false => ground,
        })
    }

    /// The shadows of the cards, before any of them: one must not fall on another.
    pub(crate) fn cast_cards(&mut self, panes: &[Area]) {
        for &a in panes {
            let r = self.radius().min(a.w / 2).min(a.h / 2);
            self.cast(a, r, CARD_LIFT);
        }
    }

    /// The page of a card, before what is on it.
    pub(crate) fn card(&mut self, editor: &Editor, a: Area) {
        self.fill(a.x, a.y, a.w, a.h, rgb(editor.settings.background));
    }

    /// The edge of a card, after it.
    pub(crate) fn finish_card(&mut self, editor: &Editor, a: Area, active: bool) {
        let r = self.radius().min(a.w / 2).min(a.h / 2);
        self.round_off(a, r, CARD_LIFT, rgb(frame_ground(editor)), (true, true));
        let line = self.card_line(editor, active);
        self.outline(a, r, self.pt(self.look.border), line);
    }

    /// The line between two panes that touch, and what says that it can be moved: a
    /// thicker one in the accent while the pointer is on it, in a gap too.
    pub(crate) fn draw_divider(&mut self, editor: &Editor, d: Area, path: &[Side], hot: bool) {
        if self.look.pane_gap == 0 {
            self.fill(d.x, d.y, d.w, d.h, rgb(divider_shade(editor)));
        }
        // A split's number in a full tree, which is what its path spells.
        let nth = path.iter().fold(1u64, |n, side| n * 2 + u64::from(*side == Side::Second));
        let t = self.toward(Moving::Hover("divider", nth), if hot { 1.0 } else { 0.0 });
        if t <= 0.01 {
            return;
        }
        let c = rgb(accent(editor));
        let c = Color::RGBA(c.r, c.g, c.b, (t.min(1.0) * 220.0) as u8);
        let (thick, end) = (self.pt(3), if self.look.pane_gap == 0 { 0 } else { self.radius() });
        let r = thick / 2;
        if d.w < d.h {
            self.fill_rounded(d.x + (d.w - thick) / 2, d.y + end, thick, d.h - 2 * end, r, c);
        } else {
            self.fill_rounded(d.x + end, d.y + (d.h - thick) / 2, d.w - 2 * end, thick, r, c);
        }
    }

    /// Where a window in hand would go.
    pub(crate) fn draw_docking(&mut self, editor: &Editor, a: Area) {
        let c = rgb(accent(editor));
        let r = self.radius();
        self.fill_rounded(a.x, a.y, a.w, a.h, r, Color::RGBA(c.r, c.g, c.b, 44));
        self.outline(a, r, self.pt(2), Color::RGBA(c.r, c.g, c.b, 200));
    }

    /// What a float is drawn on: its shadow, its page, and the bar it is dragged by,
    /// with its icon, its name, a dot when its file is not saved, and the buttons.
    pub(crate) fn draw_float(&mut self, editor: &Editor, frame: &Frame, r: zemacs_core::Rect, p: &zemacs_core::frame::Pane, focused: bool) {
        let active = focused && p.window == frame.current;
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let (a, b) = (area_of(r), self.pt(self.look.border));
        let radius = self.radius().min(a.w / 2).min(a.h / 2);
        self.cast(a, radius, FLOAT_LIFT);
        self.framed(a, radius, rgb(bg), self.card_line(editor, active));
        // The page's own chrome, a step off it: a bar in the ground's colour would be
        // a hole in something that floats.
        let bar = Area { x: a.x + b, y: a.y + b, w: a.w - 2 * b, h: frame.title_h - b };
        let ground = popup_bg(editor, if active { 0.04 } else { 0.0 });
        self.fill_round_ends(bar.x, bar.y, bar.w, bar.h, (radius - b).max(0), rgb(ground), (true, false));
        self.fill(bar.x, bar.y + bar.h - self.pt(1), bar.w, self.pt(1), rgb(mix(ground, fg, 0.10)));

        let Some(buf) = frame.window(p.window).and_then(|w| editor.buffer_by_id(w.buffer)) else { return };
        let tab = editor.tab(buf);
        let ink = rgb(mix(ground, fg, if active { 0.95 } else { 0.55 }));
        let ui = if active { Ui::body().bold() } else { Ui::body() };
        let mid = |h: i32| bar.y + (bar.h - h) / 2;
        let mut x = a.x + self.air(12);
        let end = r.x + r.w - BUTTONS.len() as i32 * frame.title_h - self.air(6);
        if let Some(icon) = &tab.icon {
            let side = self.icon_px();
            let c = if active { rgb(accent(editor)) } else { ink };
            self.draw_icon(icon, x, mid(side), side, c);
            x += side + self.pt(6);
        }
        let name = self.ui_fit(&tab.label, end - x, ui);
        x = self.ui_text(&name, x, mid(self.ui_h(ui)), ink, ui) + self.pt(6);
        if tab.unsaved {
            let d = self.pt(6);
            self.fill_rounded(x, mid(d), d, d, d / 2, rgb(accent(editor)));
        }

        for button in BUTTONS {
            let at = area_of(frame.button_rect(r, button));
            let over = frame.hover == Some((p.window, button));
            let danger = editor.theme.color(HlKind::Error, [0.8, 0.25, 0.25]);
            let (fill, ink) = match (over, button) {
                (true, Button::Close) => (Some(rgb(danger)), rgb(bg)),
                (true, _) => (Some(rgb(mix(ground, fg, 0.14))), rgb(fg)),
                (false, _) => (None, rgb(mix(ground, fg, 0.55))),
            };
            let side = (at.h * 7 / 10).min(self.pt(24));
            let (x, y) = (at.x + (at.w - side) / 2, mid(side));
            if let Some(fill) = fill {
                self.fill_rounded(x, y, side, side, self.radius_in(self.pt(4)).min(side / 2), fill);
            }
            let px = self.pt(9);
            let picture = match button {
                Button::Close => Stamp::Cross(px),
                Button::Full if frame.full == Some(p.window) => Stamp::Windows(px),
                Button::Full => Stamp::Window(px),
                Button::Dock => Stamp::Docked(px),
            };
            self.stamp(picture, None, x + (side - px) / 2, y + (side - px) / 2, ink);
        }
    }

    /// What is under a float is not known, only what it is likely to be: the page of
    /// the window there, or the ground between two.
    ///
    /// ponytail: so a float over a picture has a pixel or two of page in the tips of
    /// its lower corners. The way out is to draw it into a texture of its own.
    pub(crate) fn finish_float(&mut self, editor: &Editor, frame: &Frame, a: Area, active: bool) {
        let r = self.radius().min(a.w / 2).min(a.h / 2);
        for (h, x) in [(0, a.x), (1, a.x + a.w - 1)] {
            let ground = rgb(self.behind_float(editor, frame, x, a.y + a.h - 1));
            self.stamp(Stamp::Outside(r), Some((h, 1)), a.x + h * (a.w - r), a.y + a.h - r, ground);
        }
        for s in self.shadows(FLOAT_LIFT) {
            self.corners_of(a, r, Stamp::Shade(r, s.blur, s.dx, s.dy), s.color, (false, true));
        }
        let line = self.card_line(editor, active);
        self.outline(a, r, self.pt(self.look.border), line);
    }

    fn behind_float(&self, editor: &Editor, frame: &Frame, x: i32, y: i32) -> [f32; 3] {
        if self.look.pane_gap == 0 {
            return self.ground_at((x, y), area_of(frame.area));
        }
        let on = |r: Area| (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y);
        let panes = frame.panes(frame.area);
        let card = panes.iter().filter(|p| !frame.is_floating(p.window)).map(|p| area_of(p.rect)).find(|&r| on(r));
        card.map_or(frame_ground(editor), |sheet| self.ground_at((x, y), sheet))
    }

    /// How big an icon beside the editor's own words is.
    pub(crate) fn icon_px(&self) -> i32 {
        (self.ui_h(Ui::body()) * 9 / 10).max(1)
    }
}

/// How far off the ground a card is, and a float off the cards, in points.
const CARD_LIFT: i32 = 4;
const FLOAT_LIFT: i32 = 14;

#[cfg(test)]
mod tests {
    use super::*;

    /// A stamp's corner is used beside `fill_rounded`'s, so the two curves have to be
    /// one: what one leaves out the other covers.
    #[test]
    fn what_is_outside_a_corner_is_what_a_rounded_box_leaves_of_it() {
        for r in [1, 6, 16] {
            let (inside, outside) = (corner_mask(r), Stamp::Outside(r).pixels());
            assert_eq!(inside, Stamp::Inside(r).pixels());
            assert_eq!(inside.len(), outside.len());
            for (i, o) in inside.chunks(4).zip(outside.chunks(4)) {
                assert!((i32::from(i[3]) + i32::from(o[3]) - 255).abs() <= 1);
            }
        }
    }

    #[test]
    fn a_line_follows_the_curve_and_a_shadow_leaves_the_card_alone() {
        let at = |s: Stamp, x: i32, y: i32| s.at((x as f32 + 0.5, y as f32 + 0.5));
        let arc = Stamp::Arc(10, 2);
        // Along the middle of an edge the line is its whole width and no more.
        assert_eq!([at(arc, 9, 0), at(arc, 9, 1)].map(|c| c > 0.9), [true, true]);
        assert!(at(arc, 9, 3) < 0.1 && at(arc, 0, 0) == 0.0);
        let shade = Stamp::Shade(10, 6, 0, 3);
        // Nothing inside the curve, and more under a card than over it.
        assert_eq!(at(shade, 9, 9), 0.0);
        assert!(at(shade, 0, 19) > at(shade, 0, 0));
        assert_eq!(at(shade, 0, 0), at(shade, 19, 0), "and as much on either side");
        // A hard one is cast to the right as well.
        let hard = Stamp::Shade(10, 0, 4, 4);
        assert!(at(hard, 19, 19) > 0.9 && at(hard, 0, 0) == 0.0);
    }

    #[test]
    fn the_pictures_on_buttons_are_told_apart_and_lie_square() {
        let ink = |s: Stamp| s.pixels().chunks(4).map(|p| u32::from(p[3])).sum::<u32>();
        for n in [9, 18] {
            let all = [Stamp::Cross(n), Stamp::Window(n), Stamp::Windows(n), Stamp::Docked(n)];
            for (i, a) in all.iter().enumerate() {
                assert!(ink(*a) > 0);
                assert!(all[..i].iter().all(|b| a.pixels() != b.pixels()));
            }
            let cross = Stamp::Cross(n).pixels();
            let flipped: Vec<u8> = cross.chunks(4 * n as usize).rev().flatten().copied().collect();
            assert_eq!(cross, flipped);
        }
    }
}

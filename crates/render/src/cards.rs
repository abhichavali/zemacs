//! What a frame's windows stand on and are told apart by: the ground behind them, the
//! rounded card each is when the look puts a gap between them, the line between two
//! that touch, and the bar and buttons of one that floats.
//!
//! What a window shows is painted square, by code that knows nothing of any of this,
//! so a card's corners are taken off afterwards: the ground is painted back over
//! them, and what of the card's shadow falls there. See [`Renderer::round_off`].

use super::*;
use engine::{Fill, Form, Stamp, FAR};
use zemacs_core::frame::{Button, Frame, Side, BUTTONS};
use zemacs_paint::Affine;

/// The pictures on buttons. Drawn and not glyphs, which a font may lack or set off
/// centre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sign {
    Cross,
    Window,
    /// Two of them, one behind the other: a full one's button gives it its size back.
    Windows,
    /// One with its right half filled.
    Docked,
}

/// The ground a frame's cards and tabs stand on: a little darker than the page, or
/// lighter than one with no dark left under it.
pub(crate) fn frame_ground(editor: &Editor) -> [f32; 3] {
    modeline_bg(editor, true)
}

/// How light a colour looks, from 0 to 1.
pub(crate) fn luma([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// What a corner that is taken off something shows: one colour, or this page.
#[derive(Clone, Copy)]
enum Under {
    Ink(Color),
    Page(Area),
}

impl Renderer {
    /// The picture of a button, `side` pixels each way.
    pub(crate) fn chrome_sign(&mut self, sign: Sign, x: i32, y: i32, side: i32, color: Color) {
        let s = side as f32;
        // A pixel and a little, and twice that on a display with twice as many.
        let line = (s / 9.0).max(1.0);
        let whole = Area { x, y, w: side, h: side };
        match sign {
            Sign::Cross => {
                let long = s * 0.72 * std::f32::consts::SQRT_2 + line;
                let form = Form::full([-long / 2.0, -line / 2.0, long, line], [line / 2.0; 4]);
                let middle = Affine::shift(x as f32 + s / 2.0, y as f32 + s / 2.0);
                for turn in [45.0, -45.0] {
                    let out = middle.then_inside(Affine::turn(turn));
                    self.canvas.stamp(&Stamp { form: form.clone(), fill: Fill::Ink(ink(self.tint(color))), out, alpha: 1.0 });
                    self.draws += 1;
                }
            }
            Sign::Window => self.boxed(whole, side / 6, (-line, 0.0), color),
            Sign::Windows => {
                let step = (s * 0.26).round() as i32;
                let (front, r) = (side - step, side / 7);
                self.boxed(Area { x, y: y + step, w: front, h: front }, r, (-line, 0.0), color);
                // What shows of the other is over it and to the right of it.
                let gap = line.round() as i32;
                let behind = Area { x: x + step, y, w: front, h: front };
                for part in [
                    Area { x, y, w: side, h: step - gap },
                    Area { x: x + front + gap, y: y + step - gap, w: step - gap, h: side },
                ] {
                    self.within(part, |r_| r_.boxed(behind, r, (-line, 0.0), color));
                }
            }
            Sign::Docked => {
                self.boxed(whole, side / 6, (-line, 0.0), color);
                let half = Area { x: x + side / 2, w: side - side / 2, ..whole };
                self.within(half, |r| r.boxed(whole, side / 6, (-FAR, 0.0), color));
            }
        }
    }

    /// What a quarter circle leaves of the square of `r` pixels it is drawn in. The
    /// corner is on the left or the right (`h`) and at the top or the bottom (`v`).
    pub(crate) fn notch(&mut self, x: i32, y: i32, r: i32, (h, v): (i32, i32), color: Color) {
        let color = self.tint(color);
        if r <= 0 || color.a == 0 {
            return;
        }
        let r = r as f32;
        let (x, y) = (x as f32, y as f32);
        let hole = [x - h as f32 * r, y - v as f32 * r, 2.0 * r, 2.0 * r];
        let form = Form::Inset { at: [x, y, r, r], radii: [0.0; 4], hole, hole_radii: [r; 4], blur: 0.0 };
        self.canvas.stamp(&Stamp { form, fill: Fill::Ink(ink(color)), out: Affine::ID, alpha: 1.0 });
        self.draws += 1;
    }

    /// A line of `b` pixels just inside a rounded box.
    pub(crate) fn outline(&mut self, a: Area, r: i32, b: i32, color: Color) {
        let r = r.min(a.w / 2).min(a.h / 2).max(0);
        if b > 0 {
            self.boxed(a, r, (-b as f32, 0.0), color);
        }
    }

    /// Take the corners off something painted square: the ground back over them, on
    /// the left and on the right, under what is there of the shadow `cast` gave the
    /// box. `ends` is which, top and bottom.
    fn round_off(&mut self, a: Area, r: i32, lift: i32, ground: [Under; 2], ends: (bool, bool)) {
        let r = r.min(a.w / 2).min(a.h / 2);
        if r <= 0 {
            return;
        }
        let shadows = self.shadows(lift);
        for (h, v) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            if ![ends.0, ends.1][v as usize] {
                continue;
            }
            let (x, y) = (a.x + h * (a.w - r), a.y + v * (a.h - r));
            match ground[h as usize] {
                Under::Ink(color) => self.notch(x, y, r, (h, v), color),
                Under::Page(sheet) => self.notch_ground((x, y), r, (h, v), sheet),
            }
            self.within(Area { x, y, w: r, h: r }, |me| {
                for s in &shadows {
                    let color = me.tint(s.color);
                    let over = [a.x, a.y, a.w, a.h].map(|v| v as f32);
                    let at = [over[0] + s.dx as f32, over[1] + s.dy as f32, over[2], over[3]];
                    let radii = [r as f32; 4];
                    let form = Form::Shadow { over: Some((over, radii)), at, radii, blur: s.blur as f32 / 2.0 };
                    me.canvas.stamp(&Stamp { form, fill: Fill::Ink(ink(color)), out: Affine::ID, alpha: 1.0 });
                    me.draws += 1;
                }
            });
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
        self.round_off(a, r, CARD_LIFT, [Under::Ink(rgb(frame_ground(editor))); 2], (true, true));
        self.card_edge(editor, a, r, active);
    }

    /// What is round a pane that is a card, and a float, over what is in it.
    fn card_edge(&mut self, editor: &Editor, a: Area, r: i32, active: bool) {
        let b = self.pt(self.look.border);
        // The line says which pane has the keyboard, which two tones cannot.
        let line = self.card_line(editor, active);
        if !self.bevelled() || r > 0 {
            return self.outline(a, r, b, line);
        }
        let n = self.pt(1);
        self.outline(a, 0, n, line);
        let a = Area { x: a.x + n, y: a.y + n, w: a.w - 2 * n, h: a.h - 2 * n };
        self.relief_edges(a, b, rgb(editor.settings.background));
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
                Button::Close => Sign::Cross,
                Button::Full if frame.full == Some(p.window) => Sign::Windows,
                Button::Full => Sign::Window,
                Button::Dock => Sign::Docked,
            };
            self.chrome_sign(picture, x + (side - px) / 2, y + (side - px) / 2, px, ink);
        }
    }

    /// What is under a float is not known, only what it is likely to be: the page of
    /// the window there, or the ground between two.
    ///
    /// ponytail: so a float over a picture has a pixel or two of page in the tips of
    /// its lower corners. The way out is to draw it into a texture of its own.
    pub(crate) fn finish_float(&mut self, editor: &Editor, frame: &Frame, a: Area, active: bool) {
        let r = self.radius().min(a.w / 2).min(a.h / 2);
        let ground = [a.x, a.x + a.w - 1].map(|x| self.behind_float(editor, frame, x, a.y + a.h - 1));
        self.round_off(a, r, FLOAT_LIFT, ground, (false, true));
        self.card_edge(editor, a, r, active);
    }

    fn behind_float(&self, editor: &Editor, frame: &Frame, x: i32, y: i32) -> Under {
        if self.look.pane_gap == 0 {
            return Under::Page(area_of(frame.area));
        }
        let on = |r: Area| (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y);
        let panes = frame.panes(frame.area);
        let card = panes.iter().filter(|p| !frame.is_floating(p.window)).map(|p| area_of(p.rect)).find(|&r| on(r));
        card.map_or(Under::Ink(rgb(frame_ground(editor))), Under::Page)
    }

    /// How big an icon beside the editor's own words is.
    pub(crate) fn icon_px(&self) -> i32 {
        (self.ui_h(Ui::body()) * 9 / 10).max(1)
    }
}

/// How far off the ground a card is, and a float off the cards, in points.
const CARD_LIFT: i32 = 4;
const FLOAT_LIFT: i32 = 14;

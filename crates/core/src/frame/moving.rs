//! Moving windows: out of the tree and back into it, by the pointer or by a key.
//!
//! The pointer has a window by a [`Hold`]: [`Frame::hold`] at the press,
//! [`Frame::carry`] at every motion, then [`Frame::let_go`] or, on Escape,
//! [`Frame::call_off`]. The keyboard does one [`Arrange`] at a time.
//!
//! Both dock through [`Frame::docked`], which changes nothing and answers how
//! everything *would* be. The drag's preview is a rectangle out of that answer and
//! letting go installs the same answer, so what lights up is what you get.
//!
//! **Where a dragged window docks**: at an edge or a corner of the frame when the
//! pointer is right at it, in the pane under the pointer while ⌥ is held, and
//! nowhere else. An edge takes a push, since the zone is no deeper than a float's
//! own border: one laid flush against a side, by any point of its title bar, stays
//! a float. A pane takes a key, because every point of a float's way across the
//! frame is over one.

use super::*;

/// A window lifted out of the tree. `at` is x, y, width and height as shares of
/// the frame, so one put in a corner is still in it when the frame is resized.
#[derive(Clone, Debug, PartialEq)]
pub struct Float {
    pub window: WindowId,
    pub at: [f32; 4],
    /// Where in the tree it was, if it was.
    pub home: Option<Home>,
}

/// The place in the tree a float was lifted out of: one half of a split, with
/// the windows of `beside` in the other. Windows and not a path, because the
/// tree goes on changing while the float is out of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub beside: Vec<WindowId>,
    pub dir: Split,
    /// Whether it was the first half, and the split's ratio.
    pub first: bool,
    pub ratio: f32,
}

/// Where a float opens the first time: over the right half, clear of the edges.
pub(super) const FLOAT_AT: [f32; 4] = [0.48, 0.1, 0.48, 0.78];
/// The most of the frame a pane torn out of it takes, in quarters: with all of
/// its height a column could only be moved sideways.
const TORN: i32 = 3;

/// The buttons at the right of a float's title bar, from the edge inwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Close,
    /// Over the whole frame, and back.
    Full,
    /// Back into the tree.
    Dock,
}

pub const BUTTONS: [Button; 3] = [Button::Close, Button::Full, Button::Dock];

/// The part of a float under the pointer that does something when pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// The title bar, or the modeline of any window.
    Move,
    /// Which edges come along: -1 is left or top, 1 is right or bottom.
    Resize(i32, i32),
    Button(Button),
}

/// A side or a corner, as the direction it is in: `(-1, 0)` is the left side,
/// `(1, -1)` the corner at the top right.
pub type Snap = (i32, i32);

/// Where a window can join the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dock {
    /// A side or a corner of the frame.
    Frame(Snap),
    /// The half of this pane on that side; `(0, 0)` is its middle, where the two
    /// trade places.
    Pane(WindowId, Snap),
}

/// Where every window is.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    layout: Layout,
    floats: Vec<Float>,
    full: Option<WindowId>,
}

/// A window in hand, from the press to the release.
#[derive(Clone, Debug)]
pub struct Hold {
    pub window: WindowId,
    grip: Grip,
    /// The pixel it was taken hold of at, and the rectangle it had there.
    pub at: (i32, i32),
    rect: Rect,
    before: Placement,
    /// Whether the pointer has gone far enough to mean it. A press that never
    /// does was a click.
    pub moved: bool,
}

/// What the keyboard does to where the current window is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrange {
    /// Focus the nearest window that way.
    Focus(Snap),
    /// Into the tree at a side or corner of the frame, from wherever it is.
    Dock(Snap),
    /// A float goes that many steps right and down; a pane trades places with
    /// its neighbour that way.
    Nudge(i32, i32),
    /// That many steps wider and taller.
    Size(i32, i32),
    /// Over the whole frame, and back.
    Full,
    /// Trade places: a pane with the next one, a float with the pane under it.
    Swap,
    /// Give everything side by side, and everything stacked, equal shares.
    Balance,
    /// Focus the next float.
    NextFloat,
}

impl Placement {
    /// Two windows change places, in the tree or out of it, and in what the
    /// floats remember of where they came from.
    fn trade(&mut self, a: WindowId, b: WindowId) {
        let to = |id| if id == a { b } else if id == b { a } else { id };
        rename(&mut self.layout, &to);
        for f in &mut self.floats {
            f.window = to(f.window);
            if let Some(home) = &mut f.home {
                home.beside.iter_mut().for_each(|w| *w = to(*w));
            }
        }
    }
}

/// The end of a stretch that `v` is within `m` of, or past: -1 is the near one, 1
/// the far one.
fn end_at(v: i32, lo: i32, len: i32, m: i32) -> i32 {
    i32::from(v >= lo + len - m) - i32::from(v < lo + m)
}

/// `r` moved so that all of it is in `area`, or as much as there is room for.
fn kept_in(r: Rect, area: Rect) -> Rect {
    let keep = |at: i32, len: i32, lo: i32, of: i32| at.min(lo + of - len).max(lo);
    Rect { x: keep(r.x, r.w, area.x, area.w), y: keep(r.y, r.h, area.y, area.h), ..r }
}

/// The part of a pane the pointer is over: its middle, or the side it is nearest
/// to as a share of the pane, so that a wide one is not all top and bottom.
fn zone(r: Rect, x: i32, y: i32) -> Snap {
    let off = |v: i32, at: i32, len: i32| (v - at) as f32 / len.max(1) as f32 - 0.5;
    let (h, v) = (off(x, r.x, r.w), off(y, r.y, r.h));
    let sign = |s: f32| if s < 0.0 { -1 } else { 1 };
    match h.abs().max(v.abs()) < 0.2 {
        true => (0, 0),
        _ if h.abs() > v.abs() => (sign(h), 0),
        _ => (0, sign(v)),
    }
}

impl Frame {
    pub fn is_floating(&self, id: WindowId) -> bool {
        self.floats.iter().any(|f| f.window == id)
    }

    /// Open a float on what the current window shows, and focus it.
    pub fn open_float(&mut self) -> WindowId {
        let id = self.another();
        self.lift(id, None);
        id
    }

    /// Take a window out of the tree and float it. The only one there is stays,
    /// with a float on the same buffer over it.
    pub fn float(&mut self, id: WindowId) {
        if self.is_floating(id) || self.window(id).is_none() {
            return;
        }
        match self.unhook(id) {
            Some(home) => self.lift(id, Some(home)),
            None => drop(self.open_float()),
        }
    }

    /// Take a leaf out of the tree, answering where it was. `None` for the only
    /// one, which stays.
    fn unhook(&mut self, id: WindowId) -> Option<Home> {
        let home = home_of(&self.layout, id)?;
        remove_leaf(&mut self.layout, id);
        self.under = first_leaf(&self.layout);
        self.full = self.full.filter(|full| *full != id);
        Some(home)
    }

    fn lift(&mut self, window: WindowId, home: Option<Home>) {
        let mut at = self.last_float;
        // Not exactly over another, or there would seem to be one. Counted, since
        // one as big as the frame has nowhere else to be.
        for _ in 0..self.floats.len() {
            if self.floats.iter().any(|f| f.at == at) {
                at = [(at[0] + 0.03) % (1.0 - at[2]).max(0.03), (at[1] + 0.03) % (1.0 - at[3]).max(0.03), at[2], at[3]];
            }
        }
        self.floats.push(Float { window, at, home });
        self.current = window;
    }

    /// Put a float back where it was lifted from, or into the right half when it
    /// was not lifted from anywhere.
    pub fn put_back(&mut self, id: WindowId) {
        if let Some(i) = self.floats.iter().position(|f| f.window == id) {
            let f = self.floats.remove(i);
            rehome(&mut self.layout, id, f.home.as_ref());
            self.full = self.full.filter(|full| *full != id);
            self.focus(id);
        }
    }

    /// Where every window is now.
    pub fn placement(&self) -> Placement {
        Placement { layout: self.layout.clone(), floats: self.floats.clone(), full: self.full }
    }

    /// Put every window where `to` says. Nothing happens when it is about other
    /// windows than there are: one was opened or closed since.
    pub fn restore(&mut self, to: Placement) {
        let mut ids = leaves(&to.layout);
        ids.extend(to.floats.iter().map(|f| f.window));
        ids.sort_unstable();
        let mut here: Vec<_> = self.windows.iter().map(|w| w.id).collect();
        here.sort_unstable();
        if ids != here {
            return;
        }
        (self.layout, self.floats, self.full) = (to.layout, to.floats, to.full);
        let tree = leaves(&self.layout);
        if tree.contains(&self.current) {
            self.under = self.current;
        } else if !tree.contains(&self.under) {
            self.under = tree[0];
        }
    }

    // --- docking ----------------------------------------------------------

    /// How everything would be with window `id` let go of at `to`. `before` is
    /// how it was when it was taken hold of, which is what two windows trading
    /// places trade. `None` for the only one in the tree, or where some pane
    /// would be left with less than [`Frame::least`].
    fn docked(&self, id: WindowId, to: Dock, before: &Placement, area: Rect) -> Option<Placement> {
        if let Dock::Pane(other, (0, 0)) = to {
            let mut p = before.clone();
            p.full = None;
            p.trade(id, other);
            return Some(p);
        }
        let mut p = self.placement();
        p.full = None;
        if self.is_floating(id) {
            p.floats.retain(|f| f.window != id);
        } else if !remove_leaf(&mut p.layout, id) {
            return None;
        }
        match to {
            Dock::Pane(other, side) => replace_leaf(&mut p.layout, other, |leaf| beside(leaf, id, side)),
            Dock::Frame(to) if to.0 != 0 && to.1 != 0 => into_corner(&mut p.layout, id, to),
            Dock::Frame(side) => p.layout = beside(p.layout, id, side),
        }
        self.fits(&p.layout, area).then_some(p)
    }

    /// Where a window let go of at the pointer would go: a side or corner of the
    /// frame, always, and with `panes` a side or the middle of the pane there.
    fn dock_at(&self, id: WindowId, area: Rect, (x, y): (i32, i32), panes: bool) -> Option<Dock> {
        let near = |m: (i32, i32)| (end_at(x, area.x, area.w, m.0), end_at(y, area.y, area.h, m.1));
        let (edge, reach) = (self.edge(), self.title_h * 4);
        let side = near((edge, edge));
        if side != (0, 0) {
            // A corner is reached from along either of its sides.
            let corner = near((reach.min(area.w / 4), reach.min(area.h / 4)));
            let is_one = corner.0 != 0 && corner.1 != 0;
            return Some(Dock::Frame(if is_one { corner } else { side }));
        }
        let under = |p: &Pane| {
            // Its divider too, so that crossing one offers no less.
            let r = p.rect;
            p.window != id && Rect::new(r.x, r.y, r.w + self.seam, r.h + self.seam).contains(x, y)
        };
        let p = self.tiles(&self.layout, area).into_iter().find(under).filter(|_| panes)?;
        Some(Dock::Pane(p.window, zone(p.rect, x, y)))
    }

    /// How near an edge the pointer has to be to be at it.
    fn edge(&self) -> i32 {
        (self.title_h / 4).max(5)
    }

    // --- rectangles -------------------------------------------------------

    /// The whole of a float, title bar and border included.
    pub fn float_rect(&self, f: &Float, area: Rect) -> Rect {
        if self.full == Some(f.window) {
            return area;
        }
        let px = |share: f32, of: i32| (share * of as f32).round() as i32;
        let (w, h) = self.sized(px(f.at[2], area.w), px(f.at[3], area.h), area);
        kept_in(Rect::new(area.x + px(f.at[0], area.w), area.y + px(f.at[1], area.h), w, h), area)
    }

    /// The size a float gets in `area` when it asks for this one.
    fn sized(&self, w: i32, h: i32, area: Rect) -> (i32, i32) {
        let least = self.least();
        (w.max(least.0).min(area.w), h.max(least.1).min(area.h))
    }

    /// What is left of a float for its window.
    pub(super) fn float_pane(&self, f: &Float, area: Rect) -> Pane {
        let (r, m) = (self.float_rect(f, area), self.rim);
        Pane {
            window: f.window,
            rect: Rect::new(r.x + m, r.y + self.title_h, r.w - 2 * m, r.h - self.title_h - m),
        }
    }

    /// One button of the title bar of a float at `r`.
    pub fn button_rect(&self, r: Rect, button: Button) -> Rect {
        let i = BUTTONS.iter().position(|b| *b == button).unwrap_or(0) as i32;
        Rect::new(r.x + r.w - (i + 1) * self.title_h, r.y, self.title_h, self.title_h)
    }

    /// The float under a point, border included.
    pub(super) fn float_at(&self, area: Rect, x: i32, y: i32) -> Option<&Float> {
        self.floats.iter().rev().find(|f| self.float_rect(f, area).contains(x, y))
    }

    /// The part of a float to take hold of under a point.
    pub fn grip_at(&self, area: Rect, x: i32, y: i32) -> Option<(WindowId, Grip)> {
        for f in self.floats.iter().rev() {
            let r = self.float_rect(f, area);
            // One over the whole frame has the frame's edges, which are not its.
            let m = if self.full == Some(f.window) { 0 } else { self.edge() };
            if !Rect::new(r.x - m, r.y - m, r.w + 2 * m, r.h + 2 * m).contains(x, y) {
                continue;
            }
            if let Some(b) = BUTTONS.iter().find(|b| self.button_rect(r, **b).contains(x, y)) {
                return Some((f.window, Grip::Button(*b)));
            }
            // A corner reaches further along both of its edges.
            let grip = match (end_at(x, r.x, r.w, m), end_at(y, r.y, r.h, m)) {
                (0, 0) if y >= r.y + self.title_h => return None,
                (0, 0) => Grip::Move,
                (0, v) => Grip::Resize(end_at(x, r.x, r.w, m * 3), v),
                (h, _) => Grip::Resize(h, end_at(y, r.y, r.h, m * 3)),
            };
            return Some((f.window, grip));
        }
        None
    }

    /// Put a float at `r`, in pixels of `area`.
    pub fn place_float(&mut self, id: WindowId, r: Rect, area: Rect) {
        let share = |v: i32, of: i32| v as f32 / of.max(1) as f32;
        if let Some(f) = self.floats.iter_mut().find(|f| f.window == id) {
            f.at = [share(r.x - area.x, area.w), share(r.y - area.y, area.h), share(r.w, area.w), share(r.h, area.h)];
        }
    }

    /// Where the next float opens is where this one has been left.
    fn settle(&mut self, id: WindowId) {
        if let Some(f) = self.floats.iter().find(|f| f.window == id) {
            self.last_float = f.at;
        }
    }

    // --- the pointer ------------------------------------------------------

    /// Take hold of a window at a pixel: a float by whichever [`Grip`] is there,
    /// any window by its modeline, which is a [`Grip::Move`]. Nothing moves yet.
    pub fn hold(&self, window: WindowId, grip: Grip, area: Rect, at: (i32, i32)) -> Option<Hold> {
        let rect = match self.floats.iter().find(|f| f.window == window) {
            Some(f) => self.float_rect(f, area),
            None => self.panes(area).into_iter().find(|p| p.window == window)?.rect,
        };
        Some(Hold { window, grip, at, rect, before: self.placement(), moved: false })
    }

    /// The pointer has gone to `to` with a window in hand. `panes` is whether it
    /// may dock into the pane there. False when the window cannot come along:
    /// the only one of the tree, which has to have one.
    pub fn carry(&mut self, hold: &mut Hold, area: Rect, to: (i32, i32), panes: bool) -> bool {
        let (dx, dy) = (to.0 - hold.at.0, to.1 - hold.at.1);
        let r = match hold.grip {
            Grip::Button(_) => return true,
            Grip::Move => {
                // Far enough that it cannot have been a click, once.
                if !hold.moved {
                    if dx.abs().max(dy.abs()) < self.title_h / 3 {
                        return true;
                    }
                    if !self.pull_out(hold, area) {
                        return false;
                    }
                }
                self.docking = self.dock_at(hold.window, area, to, panes).and_then(|to| {
                    let p = self.docked(hold.window, to, &hold.before, area)?;
                    let at = self.tiles(&p.layout, area).into_iter().find(|p| p.window == hold.window)?;
                    Some((p, at.rect))
                });
                kept_in(Rect::new(hold.rect.x + dx, hold.rect.y + dy, hold.rect.w, hold.rect.h), area)
            }
            Grip::Resize(h, v) => {
                // The far edge stays where it is, whichever one is moving.
                let edge = |at: i32, len: i32, d: i32, side: i32, least: i32, lo: i32, hi: i32| match side {
                    1 => (at, (len + d).clamp(least, (hi - at).max(least))),
                    -1 => {
                        let to = (at + d).clamp(lo, (at + len - least).max(lo));
                        (to, at + len - to)
                    }
                    _ => (at, len),
                };
                let (r, least) = (hold.rect, self.least());
                let (x, w) = edge(r.x, r.w, dx, h, least.0, area.x, area.x + area.w);
                let (y, h) = edge(r.y, r.h, dy, v, least.1, area.y, area.y + area.h);
                Rect::new(x, y, w, h)
            }
        };
        hold.moved = true;
        self.place_float(hold.window, r, area);
        true
    }

    /// Make a window that is about to be moved one that can be: a pane is lifted
    /// out of the tree, and one over the whole frame gets its own size back. The
    /// pixel it is held by stays on the same part of it. False for the only pane.
    fn pull_out(&mut self, hold: &mut Hold, area: Rect) -> bool {
        let id = hold.window;
        let size = match self.floats.iter().position(|f| f.window == id) {
            Some(_) if self.full != Some(id) => return true,
            Some(i) => {
                self.full = None;
                let r = self.float_rect(&self.floats[i], area);
                (r.w, r.h)
            }
            None => {
                let pane = self.tiles(&self.layout, area).into_iter().find(|p| p.window == id);
                let (Some(pane), Some(home)) = (pane, self.unhook(id)) else { return false };
                self.lift(id, Some(home));
                let most = |v: i32| v * TORN / 4;
                (pane.rect.w.min(most(area.w)), (pane.rect.h + self.title_h).min(most(area.h)))
            }
        };
        let (w, h) = self.sized(size.0, size.1, area);
        let (r, (x, y)) = (hold.rect, hold.at);
        let across = (x - r.x) as f32 / r.w.max(1) as f32;
        // By its title it hangs from the pointer, by its modeline it stands on it.
        let bottom = r.y + r.h;
        let top = if y - r.y <= bottom - y { r.y } else { bottom - h };
        hold.rect = Rect::new(x - (across * w as f32).round() as i32, top, w, h);
        true
    }

    /// The button came up: a window over a place that offered to take it goes
    /// into it, and any other stays where it is.
    pub fn let_go(&mut self, hold: Hold) {
        if let Some((to, _)) = self.docking.take() {
            self.restore(to);
        }
        self.settle(hold.window);
    }

    /// Put everything back to how it was when the window was taken hold of.
    pub fn call_off(&mut self, hold: Hold) {
        self.docking = None;
        self.restore(hold.before);
    }

    // --- the keyboard -----------------------------------------------------

    /// Do `op` to the current window, or say why not.
    pub fn arrange(&mut self, op: Arrange) -> Result<(), &'static str> {
        let (id, area) = (self.current, self.area);
        let floating = self.floats.iter().find(|f| f.window == id).cloned();
        match (op, floating) {
            (Arrange::Focus(to), _) => {
                let next = self.toward(to, true).ok_or("no window that way")?;
                self.focus(next);
            }
            (Arrange::Dock(_), _) if self.layout == Layout::Leaf(id) => return Err("this pane is the only one"),
            (Arrange::Dock(to), _) => {
                let p = self.docked(id, Dock::Frame(to), &self.placement(), area);
                self.restore(p.ok_or("no room for another pane there")?);
            }
            (Arrange::Nudge(dx, dy) | Arrange::Size(dx, dy), Some(f)) => {
                // From the place it has when it is not over the whole frame.
                self.full = None;
                let r = self.float_rect(&f, area);
                let step = self.title_h;
                let r = match op {
                    Arrange::Nudge(..) => Rect::new(r.x + dx * step * 2, r.y + dy * step * 2, r.w, r.h),
                    _ => {
                        let (w, h) = self.sized(r.w + dx * step, r.h + dy * step, area);
                        Rect::new(r.x, r.y, w, h)
                    }
                };
                self.place_float(id, kept_in(r, area), area);
                self.settle(id);
            }
            (Arrange::Nudge(dx, dy), None) => {
                let other = self.toward((dx.signum(), dy.signum()), false).ok_or("no pane that way")?;
                self.trade(id, other);
            }
            (Arrange::Size(dw, dh), None) => {
                self.full = None;
                self.widen(id, dw * self.title_h, dh * self.title_h)?;
            }
            (Arrange::Full, _) if self.windows.len() == 1 => return Err("this window is the only one"),
            (Arrange::Full, _) => self.full = (self.full != Some(id)).then_some(id),
            (Arrange::Swap, Some(_)) => self.trade(id, self.under),
            (Arrange::Swap, None) => {
                let panes = leaves(&self.layout);
                if panes.len() == 1 {
                    return Err("this pane is the only one");
                }
                let i = panes.iter().position(|w| *w == id).unwrap_or(0);
                self.trade(id, panes[(i + 1) % panes.len()]);
            }
            (Arrange::Balance, _) => {
                self.full = None;
                balance(&mut self.layout);
            }
            (Arrange::NextFloat, _) => {
                let mut ids: Vec<_> = self.floats.iter().map(|f| f.window).collect();
                let top = *ids.last().ok_or("no window floats")?;
                ids.sort_unstable();
                self.focus(match ids.iter().position(|f| *f == id) {
                    Some(i) => ids[(i + 1) % ids.len()],
                    None => top,
                });
            }
        }
        Ok(())
    }

    /// Two windows trade places, floating or not. Focus stays with the window.
    fn trade(&mut self, a: WindowId, b: WindowId) {
        let mut p = self.placement();
        p.trade(a, b);
        p.full = None;
        self.restore(p);
    }

    /// The nearest window that way. A pane's neighbours are panes and a float's
    /// are floats, and with `any` the other kind answers when there is none:
    /// panes lie edge to edge, so which is next is plain, and a float over two of
    /// them is next to neither.
    fn toward(&self, (dx, dy): Snap, any: bool) -> Option<WindowId> {
        let id = self.current;
        let mut all = self.tiles(&self.layout, self.area);
        all.extend(self.floats.iter().map(|f| self.float_pane(f, self.area)));
        let me = all.iter().find(|p| p.window == id)?.rect;
        let gap = |a: i32, al: i32, b: i32, bl: i32| (b - (a + al)).max(a - (b + bl)).max(0);
        // How far it is that way, and how far aside of it, for one that is.
        let score = |r: Rect, edges: bool| {
            let along = (r.x + r.w / 2 - me.x - me.w / 2) * dx + (r.y + r.h / 2 - me.y - me.h / 2) * dy;
            let (clear, aside) = match dx {
                0 => (gap(me.y, me.h, r.y, r.h), gap(me.x, me.w, r.x, r.w)),
                _ => (gap(me.x, me.w, r.x, r.w), gap(me.y, me.h, r.y, r.h)),
            };
            (along > 0 && (clear > 0 || !edges)).then_some(along + 4 * aside)
        };
        let nearest = |floats: bool| {
            let kind = all.iter().filter(|p| p.window != id && self.is_floating(p.window) == floats);
            let edges = !floats && !self.is_floating(id);
            kind.filter_map(|p| Some((score(p.rect, edges)?, p.window))).min().map(|(_, w)| w)
        };
        let kind = self.is_floating(id);
        nearest(kind).or_else(|| any.then(|| nearest(!kind)).flatten())
    }

    /// Give a pane more room, by the nearest divider that has any to give.
    fn widen(&mut self, id: WindowId, dw: i32, dh: i32) -> Result<(), &'static str> {
        let path = path_to(&self.layout, id).unwrap_or_default();
        let (dir, by) = if dw != 0 { (Split::Columns, dw) } else { (Split::Rows, dh) };
        let dividers = self.dividers(self.area);
        let near = dividers.iter().filter(|d| d.dir == dir && path.starts_with(&d.path));
        let d = near.max_by_key(|d| d.path.len()).ok_or("no pane beside it to give or take room")?;
        let by = if path[d.path.len()] == Side::First { by } else { -by };
        self.drag_divider(d, d.rect.x + by, d.rect.y + by);
        Ok(())
    }
}

// --- the tree, taken apart and put together -------------------------------

fn join(node: Layout, id: WindowId, dir: Split, first: bool, ratio: f32) -> Layout {
    let (a, b) = match first {
        true => (Layout::Leaf(id), node),
        false => (node, Layout::Leaf(id)),
    };
    Layout::Split { dir, ratio, first: Box::new(a), second: Box::new(b) }
}

/// `node` and a leaf for `id` in halves, the leaf on the side `to` names.
pub(super) fn beside(node: Layout, id: WindowId, to: Snap) -> Layout {
    let dir = if to.0 != 0 { Split::Columns } else { Split::Rows };
    join(node, id, dir, to.0 < 0 || to.1 < 0, 0.5)
}

/// A leaf for `id` in the corner `to` names: half of what is on that side of the
/// frame, which is a quarter. While one pane is all of the frame there is no such
/// side, and a quarter would leave it an L, so a corner is then the half it is in.
fn into_corner(node: &mut Layout, id: WindowId, to: Snap) {
    let (half, side) = match node {
        Layout::Leaf(_) => (node, (to.0, 0)),
        Layout::Split { dir: Split::Columns, first, second, .. } => (if to.0 < 0 { &mut **first } else { second }, (0, to.1)),
        Layout::Split { dir: Split::Rows, first, second, .. } => (if to.1 < 0 { &mut **first } else { second }, (to.0, 0)),
    };
    *half = beside(half.clone(), id, side);
}

/// What [`rehome`] would bring the leaf holding `id` back to where it is.
fn home_of(node: &Layout, id: WindowId) -> Option<Home> {
    let Layout::Split { dir, ratio, first, second } = node else { return None };
    let home = |other: &Layout, first| Home { beside: leaves(other), dir: *dir, first, ratio: *ratio };
    match (first.as_ref(), second.as_ref()) {
        (Layout::Leaf(a), other) if *a == id => Some(home(other, true)),
        (other, Layout::Leaf(b)) if *b == id => Some(home(other, false)),
        (a, b) => home_of(a, id).or_else(|| home_of(b, id)),
    }
}

/// `node` with `id` back where `home` says it was, or as near as what is left of
/// the windows it was beside allows. With none of them it has nowhere to go back
/// to and takes the right half.
fn rehome(node: &mut Layout, id: WindowId, home: Option<&Home>) {
    /// Beside the smallest subtree with all of `left` in it.
    fn put(node: &mut Layout, left: &[WindowId], id: WindowId, home: &Home) {
        let has = |n: &Layout| left.iter().all(|w| leaves(n).contains(w));
        match node {
            Layout::Split { first, .. } if has(first) => put(first, left, id, home),
            Layout::Split { second, .. } if has(second) => put(second, left, id, home),
            all => *all = join(all.clone(), id, home.dir, home.first, home.ratio),
        }
    }
    let here = leaves(node);
    let left = |home: &Home| home.beside.iter().copied().filter(|w| here.contains(w)).collect::<Vec<_>>();
    match home.map(|h| (h, left(h))).filter(|(_, left)| !left.is_empty()) {
        Some((home, left)) => put(node, &left, id, home),
        None => *node = beside(node.clone(), id, (1, 0)),
    }
}

/// Equal shares for everything side by side, and for everything stacked.
fn balance(node: &mut Layout) {
    fn count(node: &Layout, along: Split) -> usize {
        match node {
            Layout::Split { dir, first, second, .. } if *dir == along => count(first, along) + count(second, along),
            _ => 1,
        }
    }
    if let Layout::Split { dir, ratio, first, second } = node {
        let (a, b) = (count(first, *dir), count(second, *dir));
        *ratio = a as f32 / (a + b) as f32;
        balance(first);
        balance(second);
    }
}

/// The way from the root to the leaf holding `id`.
fn path_to(node: &Layout, id: WindowId) -> Option<Vec<Side>> {
    match node {
        Layout::Leaf(found) => (*found == id).then(Vec::new),
        Layout::Split { first, second, .. } => [(Side::First, first), (Side::Second, second)]
            .into_iter()
            .find_map(|(side, n)| path_to(n, id).map(|rest| [vec![side], rest].concat())),
    }
}

/// Every leaf called something else.
fn rename(node: &mut Layout, to: &impl Fn(WindowId) -> WindowId) {
    match node {
        Layout::Leaf(id) => *id = to(*id),
        Layout::Split { first, second, .. } => {
            rename(first, to);
            rename(second, to);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { x: 0, y: 0, w: 1000, h: 600 };

    fn frame() -> Frame {
        let mut f = Frame::new(0);
        f.area = AREA;
        f
    }

    fn rect(f: &Frame, id: WindowId) -> Rect {
        match f.floats.iter().find(|x| x.window == id) {
            Some(x) => f.float_rect(x, AREA),
            None => f.panes(AREA).iter().find(|p| p.window == id).unwrap().rect,
        }
    }

    /// Drag `id` by `grip` from one pixel to another and let go there. The
    /// preview, if there was one, has to be where it went.
    fn drag(f: &mut Frame, id: WindowId, grip: Grip, from: (i32, i32), to: (i32, i32), panes: bool) -> Rect {
        let mut hold = f.hold(id, grip, AREA, from).unwrap();
        assert!(f.carry(&mut hold, AREA, to, panes));
        let shown = f.docking.as_ref().map(|d| d.1);
        f.let_go(hold);
        let got = rect(f, id);
        assert!(shown.is_none_or(|s| s == got), "the preview is where it goes: {shown:?} {got:?}");
        assert_eq!(shown.is_none(), f.is_floating(id));
        got
    }

    /// By a point of its title bar that is not a button.
    fn drop_at(f: &mut Frame, id: WindowId, to: (i32, i32), panes: bool) -> Rect {
        let r = rect(f, id);
        drag(f, id, Grip::Move, (r.x + 50, r.y + 12), to, panes)
    }

    /// By the middle of its modeline.
    fn tear(f: &mut Frame, id: WindowId, to: (i32, i32), panes: bool) -> Rect {
        let r = rect(f, id);
        drag(f, id, Grip::Move, (r.x + r.w / 2, r.y + r.h - 10), to, panes)
    }

    #[test]
    fn a_float_is_over_the_tree_and_leaves_it_alone() {
        let mut f = Frame::new(7);
        let id = f.open_float();
        assert_eq!((f.current, f.window(id).unwrap().buffer), (id, 7));
        let panes = f.panes(AREA);
        assert_eq!(panes[0].rect, AREA, "what is under it keeps its space");
        let r = panes[1].rect;
        assert_eq!(f.window_at(AREA, r.x + 5, r.y + 5), Some(id));
        assert_eq!(f.window_at(AREA, 10, 10), Some(0));
        assert_eq!(f.window_at(AREA, r.x + 5, r.y - 5), None, "its title bar is no window's text");
        // Round the cycle, and closed again.
        f.focus_next();
        assert_eq!(f.current, 0);
        f.focus_next();
        assert_eq!(f.current, id);
        assert!(f.close_current());
        assert_eq!((f.current, f.floats.len(), f.windows.len()), (0, 0, 1));
        assert!(!f.close_current());
    }

    #[test]
    fn a_float_is_dragged_by_its_title_and_resized_by_its_edges() {
        let mut f = frame();
        let id = f.open_float();
        let r = rect(&f, id);
        let title = (r.x + 50, r.y + 12);
        assert_eq!(f.grip_at(AREA, title.0, title.1), Some((id, Grip::Move)));
        let got = drag(&mut f, id, Grip::Move, title, (title.0 - 100, title.1 + 20), false);
        assert_eq!(got, Rect::new(r.x - 100, r.y + 20, r.w, r.h));

        f.place_float(id, r, AREA);
        let corner = (r.x + r.w, r.y + r.h);
        assert_eq!(f.grip_at(AREA, corner.0, corner.1), Some((id, Grip::Resize(1, 1))));
        let got = drag(&mut f, id, Grip::Resize(1, 1), corner, (corner.0 - 60, corner.1 - 40), false);
        assert_eq!(got, Rect::new(r.x, r.y, r.w - 60, r.h - 40));
        f.place_float(id, r, AREA);
        let got = drag(&mut f, id, Grip::Resize(-1, 0), (r.x, 200), (r.x + 30, 200), false);
        assert_eq!(got, Rect::new(r.x + 30, r.y, r.w - 30, r.h), "the far edge stays put");
        let got = drag(&mut f, id, Grip::Resize(-1, 0), (r.x + 30, 200), (5000, 200), false);
        assert_eq!((got.x + got.w, got.w), (r.x + r.w, f.least().0), "and no smaller than is of use");
        assert_eq!(f.grip_at(AREA, got.x + got.w / 2, got.y + got.h / 2), None, "its text is not a handle");
        // The buttons are the buttons to their last pixel.
        let b = f.button_rect(got, Button::Close);
        assert_eq!(f.grip_at(AREA, b.x + b.w - 1, b.y), Some((id, Grip::Button(Button::Close))));
    }

    #[test]
    fn a_float_dropped_at_a_side_or_a_corner_joins_the_tree() {
        // One window: any corner on the right is the right half.
        let mut f = frame();
        let a = f.open_float();
        let got = drop_at(&mut f, a, (995, 5), false);
        assert_eq!((got.x + got.w, got.y, got.h), (1000, 0, 600));
        assert!(f.floats.is_empty());
        // Two columns: the corner is the corner.
        let b = f.open_float();
        let got = drop_at(&mut f, b, (999, 599), false);
        assert_eq!((got.x + got.w, got.y + got.h), (1000, 600));
        assert!(got.w < 501 && got.h < 301, "{got:?}");
        // And still a quarter when there is more than one pane on that side.
        let c = f.open_float();
        let got = drop_at(&mut f, c, (999, 599), false);
        assert_eq!((got.x + got.w, got.y + got.h, got.h), (1000, 600, 298));
        // A side is half of everything, the top like the others.
        for (to, want) in [((2, 300), Rect::new(0, 0, 498, 600)), ((500, 1), Rect::new(0, 0, 1000, 298)), ((500, -40), Rect::new(0, 0, 1000, 298))] {
            let mut f = frame();
            f.split(Split::Columns);
            let id = f.open_float();
            assert_eq!(drop_at(&mut f, id, to, false), want);
        }
    }

    /// Up against a side is where people put things, and the title bar is at the
    /// top of what they are holding.
    #[test]
    fn a_float_laid_flush_against_an_edge_stays_a_float() {
        let mut f = frame();
        let id = f.open_float();
        let r = rect(&f, id);
        let edge = f.edge();
        let first = (r.x + edge, r.y + edge);
        assert_eq!(f.grip_at(AREA, first.0, first.1), Some((id, Grip::Move)), "the very corner of what moves it");
        let got = drag(&mut f, id, Grip::Move, first, (edge, edge), false);
        assert_eq!((got.x, got.y), (0, 0));
        // Over the text of a pane it only moves; with the key held it is offered.
        assert!(f.is_floating(id));
        drop_at(&mut f, id, (300, 300), false);
        assert!(f.is_floating(id));
        drop_at(&mut f, id, (100, 300), true);
        assert!(!f.is_floating(id));
    }

    #[test]
    fn a_pane_is_torn_out_by_its_modeline_and_the_drag_goes_on() {
        let mut f = frame();
        let left = f.current;
        let right = f.split(Split::Columns);
        let was = f.placement();
        let r = rect(&f, right);
        let from = (r.x + 100, r.y + r.h - 10);

        // A hand that wobbles has clicked.
        let mut hold = f.hold(right, Grip::Move, AREA, from).unwrap();
        assert!(f.carry(&mut hold, AREA, (from.0 + 3, from.1 - 3), false));
        assert!(!hold.moved);
        assert_eq!(f.placement(), was);

        // Past that it is in the hand, by its modeline still, and what it left
        // has the room.
        let to = (from.0 - 80, from.1 - 60);
        assert!(f.carry(&mut hold, AREA, to, false));
        assert!(hold.moved && f.is_floating(right));
        assert_eq!(rect(&f, left), AREA);
        let r2 = rect(&f, right);
        assert_eq!((r2.x, r2.w), (r.x - 80, r.w));
        assert!(r2.h < AREA.h && r2.contains(to.0, to.1) && r2.y + r2.h - to.1 <= 24, "{r2:?} {to:?}");

        // Called off, everything is as it was.
        f.call_off(hold);
        assert_eq!(f.placement(), was);

        // The only pane has nothing to leave behind.
        f.close(right);
        let mut hold = f.hold(left, Grip::Move, AREA, (500, 590)).unwrap();
        assert!(!f.carry(&mut hold, AREA, (300, 300), true));
        assert_eq!(f.layout, Layout::Leaf(left));
    }

    #[test]
    fn a_window_dropped_on_a_pane_takes_that_half_of_it_or_its_place() {
        let two = || {
            let mut f = frame();
            let left = f.current;
            let right = f.split(Split::Columns);
            (f, left, right)
        };
        let half = Rect::new(0, 0, 498, 600);
        for (to, want) in [
            ((20, 300), Rect::new(0, 0, 247, 600)),
            ((480, 300), Rect::new(251, 0, 247, 600)),
            ((250, 20), Rect::new(0, 0, 498, 298)),
            ((250, 580), Rect::new(0, 302, 498, 298)),
        ] {
            let (mut f, left, right) = two();
            let id = f.open_float();
            assert_eq!(drop_at(&mut f, id, to, true), want);
            assert!(rect(&f, left).w <= half.w && rect(&f, right).x == 502);
        }
        // The middle: the pane goes to where the float was.
        let (mut f, left, _) = two();
        let id = f.open_float();
        let was = rect(&f, id);
        assert_eq!(drop_at(&mut f, id, (250, 300), true), half);
        assert_eq!((rect(&f, left), f.current), (was, id));
        // And two panes trade.
        let (mut f, left, right) = two();
        assert_eq!(tear(&mut f, right, (500, 300), true), half, "the left one has all of the frame while it is up");
        assert_eq!(rect(&f, left).x, 502);
        assert!(f.floats.is_empty());
    }

    #[test]
    fn a_pane_goes_back_to_where_it_was_lifted_from() {
        let mut f = frame();
        let a = f.current;
        let b = f.split(Split::Columns);
        let c = f.split(Split::Rows);
        let d = f.dividers(AREA)[1].clone();
        f.drag_divider(&d, 0, 400);
        let was = f.layout.clone();
        for id in [a, b, c] {
            f.float(id);
            assert!(f.is_floating(id));
            f.put_back(id);
            assert_eq!((&f.layout, f.current), (&was, id));
        }
        // The window it was beside is gone: the right half.
        f.float(b);
        f.close(c);
        f.put_back(b);
        assert_eq!(leaves(&f.layout), vec![a, b]);
    }

    #[test]
    fn a_split_made_from_a_float_splits_what_is_under_it() {
        let mut f = Frame::new(0);
        f.open_float();
        let id = f.split(Split::Columns);
        assert!(!f.is_floating(id));
        assert_eq!(leaves(&f.layout), vec![0, id]);
        // The last window of the tree gives its place to a float.
        let mut f = Frame::new(0);
        let id = f.open_float();
        assert!(f.close(0));
        assert_eq!((f.layout.clone(), f.current), (Layout::Leaf(id), id));
    }

    #[test]
    fn a_window_over_the_whole_frame_hides_the_rest_until_one_of_them_is_wanted() {
        let mut f = frame();
        let left = f.current;
        let right = f.split(Split::Columns);
        assert!(f.arrange(Arrange::Full).is_ok());
        assert_eq!(f.panes(AREA), vec![Pane { window: right, rect: AREA }]);
        assert!(f.dividers(AREA).is_empty());
        // One opened now is over it, and closed leaves it as it was.
        let id = f.open_float();
        assert_eq!(f.panes(AREA).len(), 2);
        f.close(id);
        assert_eq!((f.current, f.full), (right, Some(right)));
        f.focus(left);
        assert_eq!(f.panes(AREA).len(), 2);

        // A float: title bar and all, its own size again when it is dragged off.
        let id = f.open_float();
        let r = rect(&f, id);
        assert!(f.arrange(Arrange::Full).is_ok());
        assert_eq!((f.panes(AREA).len(), rect(&f, id)), (1, AREA));
        assert_eq!(f.grip_at(AREA, 1, 300), None, "the frame's edges are not its own");
        let got = drag(&mut f, id, Grip::Move, (500, 12), (500, 112), false);
        assert_eq!((got.w, got.h, got.y), (r.w, r.h, 100));
        assert!(got.contains(500, 112));
    }

    #[test]
    fn the_keyboard_does_what_the_pointer_does() {
        let mut f = frame();
        let left = f.current;
        assert_eq!(f.arrange(Arrange::Dock((1, 0))), Err("this pane is the only one"));
        assert!(f.arrange(Arrange::Focus((1, 0))).is_err());
        assert!(f.arrange(Arrange::NextFloat).is_err());
        let right = f.split(Split::Columns);
        let below = f.split(Split::Rows);
        let go = |f: &mut Frame, op| {
            f.arrange(op).unwrap();
            f.current
        };
        // Focus goes by where things are, and stops at the edge.
        assert_eq!(go(&mut f, Arrange::Focus((0, -1))), right);
        assert_eq!(go(&mut f, Arrange::Focus((-1, 0))), left);
        assert!(f.arrange(Arrange::Focus((-1, 0))).is_err());
        // A pane is moved past its neighbour and keeps the keyboard.
        f.focus(below);
        assert_eq!(go(&mut f, Arrange::Nudge(-1, 0)), below);
        assert_eq!(leaves(&f.layout), vec![below, right, left]);
        go(&mut f, Arrange::Swap);
        assert_eq!(leaves(&f.layout), vec![right, below, left]);
        // Or out to a side, whatever it was in.
        go(&mut f, Arrange::Dock((0, 1)));
        assert_eq!(rect(&f, below), Rect::new(0, 302, 1000, 298));
        // Its size is the divider's to give.
        go(&mut f, Arrange::Size(0, 2));
        assert_eq!(rect(&f, below).h, 298 + 2 * f.title_h);
        assert!(f.arrange(Arrange::Size(1, 0)).is_err());

        // A float is moved and sized, on the frame.
        let id = f.open_float();
        let r = rect(&f, id);
        go(&mut f, Arrange::Nudge(-1, 1));
        go(&mut f, Arrange::Size(-2, 0));
        assert_eq!(rect(&f, id), Rect::new(r.x - 48, r.y + 48, r.w - 48, r.h));
        go(&mut f, Arrange::Nudge(-99, -99));
        assert_eq!((rect(&f, id).x, rect(&f, id).y), (0, 0));
        let other = f.open_float();
        assert_eq!(go(&mut f, Arrange::NextFloat), id);
        assert_eq!(go(&mut f, Arrange::NextFloat), other);
        // And trades with the pane that had the keyboard before it.
        go(&mut f, Arrange::Swap);
        assert!(!f.is_floating(other) && f.is_floating(below));
    }

    #[test]
    fn every_pane_keeps_a_size_that_is_of_use() {
        let mut f = frame();
        for _ in 0..4 {
            f.split(Split::Columns);
        }
        let least = f.least().0;
        assert!(f.panes(AREA).iter().all(|p| p.rect.w >= least), "halving five times over would give 60 pixels");
        // A divider stops there too.
        let d = f.dividers(AREA)[0].clone();
        f.drag_divider(&d, 0, 300);
        assert_eq!(f.panes(AREA)[0].rect.w, least);
        f.arrange(Arrange::Balance).unwrap();
        let widths: Vec<_> = f.panes(AREA).iter().map(|p| p.rect.w).collect();
        assert!(widths.iter().max().unwrap() - widths.iter().min().unwrap() <= 4, "{widths:?}");
        // One more has no room, so a split is refused, and a float is offered
        // none and stays one.
        assert!(!f.can_split(Split::Columns) && f.can_split(Split::Rows));
        let id = f.open_float();
        let was = f.layout.clone();
        drop_at(&mut f, id, (999, 300), false);
        assert!(f.is_floating(id));
        assert_eq!(f.arrange(Arrange::Dock((1, 0))), Err("no room for another pane there"));
        assert_eq!(f.layout, was);
        // It can still go over or under them.
        let got = drop_at(&mut f, id, (500, 599), false);
        assert_eq!((got.w, got.y + got.h), (1000, 600));
    }

    /// Floats are kept as shares of the frame, and no share of a small one may
    /// put a title bar where no pointer reaches it.
    #[test]
    fn floats_stay_in_reach_when_the_frame_shrinks() {
        let mut f = frame();
        let id = f.open_float();
        drop_at(&mut f, id, (900, 500), false);
        for area in [Rect::new(0, 0, 500, 300), Rect::new(0, 0, 150, 90), Rect::new(0, 0, 20, 8)] {
            let r = f.float_rect(&f.floats[0], area);
            assert!(r.x >= 0 && r.y >= 0 && r.x + r.w <= area.w && r.y + r.h <= area.h, "{r:?} in {area:?}");
        }
    }

    /// Escape after a window went away under the hand holding another.
    #[test]
    fn a_placement_of_other_windows_is_not_put_back() {
        let mut f = frame();
        let right = f.split(Split::Columns);
        let id = f.open_float();
        let r = rect(&f, id);
        let mut hold = f.hold(id, Grip::Move, AREA, (r.x + 50, r.y + 12)).unwrap();
        assert!(f.carry(&mut hold, AREA, (999, 300), false));
        f.close(right);
        f.let_go(hold);
        assert!(f.is_floating(id));
        assert_eq!(leaves(&f.layout), vec![0]);
    }
}

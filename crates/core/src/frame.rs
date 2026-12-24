//! Frames, windows, and the layout that arranges them.
//!
//! The Emacs vocabulary, because it is the one that distinguishes the three
//! things that actually differ:
//!
//! * a **buffer** is text — it lives in the editor, not in any window;
//! * a **window** is a viewport onto a buffer, with its own cursor and scroll,
//!   so the same buffer shown twice scrolls independently;
//! * a **frame** is an OS window, holding a tree of windows.
//!
//! Layout is a binary tree and the arithmetic here is **pure**: [`Frame::panes`]
//! turns a tree plus a rectangle into per-window rectangles, and nothing in this
//! file knows about SDL. That is deliberate — the renderer and the mouse
//! hit-testing in the app must agree exactly on where a divider is, and the only
//! way to guarantee that is for both to call the same function.
//!
//! A window is in the tree, or it **floats**: lifted out of it and drawn over
//! what is there, with a title bar to drag it by and edges to resize it by. It
//! is the same window on the same buffer either way, so nothing that works in a
//! split has to be taught about floats.
//!
//! The pointer moves a window with a [`Hold`] ([`Frame::hold`], [`Frame::carry`],
//! [`Frame::let_go`], [`Frame::call_off`]) and the keyboard with an [`Arrange`].
//! Both go through [`Frame::docked`], which answers how everything would be
//! afterwards: the preview is read off that answer and the drop installs it, so
//! the two cannot differ.
//!
//! The split directions are named after the *result* rather than the divider,
//! because "horizontal split" means opposite things in vim and Emacs:
//! [`Split::Columns`] puts windows side by side, [`Split::Rows`] stacks them.

/// Stable handle for a buffer. Indices would not survive buffers being closed.
pub type BufferId = usize;

/// Stable handle for a window within its frame.
pub type WindowId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// How a split arranges its two children.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    /// Side by side, divider running top-to-bottom. `C-<ret>`.
    Columns,
    /// Stacked, divider running left-to-right. `C-M-<ret>`.
    Rows,
}

/// Which child of a split — the path type for addressing a divider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    First,
    Second,
}

/// The window tree. A leaf is one window; a split is two subtrees and the
/// fraction of the space the first one gets.
#[derive(Clone, Debug, PartialEq)]
pub enum Layout {
    Leaf(WindowId),
    Split {
        dir: Split,
        /// Share of the parent given to `first`, clamped to [`MIN_RATIO`].
        ratio: f32,
        first: Box<Layout>,
        second: Box<Layout>,
    },
}

/// Smallest share a pane can be dragged to — enough to stay grabbable.
pub const MIN_RATIO: f32 = 0.08;
/// Divider thickness in pixels. Also the mouse grab tolerance.
pub const DIVIDER: i32 = 4;

/// A window and the rectangle it occupies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    pub window: WindowId,
    pub rect: Rect,
}

/// A draggable divider: where it is, which way it moves, and how to address the
/// split it belongs to.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    pub rect: Rect,
    pub dir: Split,
    /// Route from the root to the split, so [`Frame::set_ratio`] can find it.
    pub path: Vec<Side>,
    /// The area the split was given — the drag converts a pixel to a ratio
    /// against this.
    pub area: Rect,
}

/// A window lifted out of the tree. `at` is x, y, width and height as shares of
/// the frame, so one put in a corner is still in it when the frame is resized.
#[derive(Clone, Debug, PartialEq)]
pub struct Float {
    pub window: WindowId,
    pub at: [f32; 4],
    /// Where in the tree it came from, if it did.
    pub home: Option<Home>,
}

/// The place in the tree a float was lifted out of: one half of a split, with
/// the windows of `beside` in the other. Windows and not a path, because the
/// tree goes on changing while the float is out of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub beside: Vec<WindowId>,
    pub dir: Split,
    /// Whether it was the first half, and what share that half had.
    pub first: bool,
    pub ratio: f32,
}

/// Where a float opens the first time: over the right half, clear of the edges.
const FLOAT_AT: [f32; 4] = [0.48, 0.1, 0.48, 0.78];
/// The most of the frame a pane torn out of it takes, in quarters: with all of
/// its height a column could only be moved sideways.
const TORN: i32 = 3;

/// The buttons at the right of a float's title bar, from the edge inwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Close,
    /// Over the whole frame, and back.
    Full,
    /// Into the tree.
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

/// Where a window can be let go of to join the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dock {
    /// A side or a corner of the frame.
    Frame(Snap),
    /// A side of this pane, half of which it takes; `(0, 0)` is the middle, and
    /// the two trade places.
    Pane(WindowId, Snap),
}

/// Where every window is. What a drag that is called off goes back to, and what
/// [`Frame::docked`] answers before anything has moved.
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
    at: (i32, i32),
    rect: Rect,
    before: Placement,
    /// Whether the pointer has gone far enough to mean it. A press that never
    /// does was a click.
    pub moved: bool,
}

/// What the keyboard does to where the current window is. Directions are
/// [`Snap`]s.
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
    /// Give the panes of every row and column equal shares.
    Balance,
    /// Focus the next float.
    NextFloat,
    /// Take the window in hand: the keys arrange it until [`Arrange::Done`], and
    /// [`Arrange::CallOff`] puts everything back.
    Hand,
    Done,
    CallOff,
}

/// A viewport onto a buffer.
#[derive(Clone, Debug)]
pub struct Window {
    pub id: WindowId,
    pub buffer: BufferId,
    /// Cursor and scroll live here, not in the buffer: the same buffer shown in
    /// two windows has two cursors.
    pub cursor: usize,
    pub scroll: usize,
    /// Rows of line `scroll` hidden above the top edge. See `Editor::scroll_row`.
    pub scroll_row: usize,
    /// Pixels of the top row above the edge. See `Editor::scroll_px`.
    pub scroll_px: (usize, usize, i32),
    /// This pane's measurements, written by the renderer each frame.
    pub pane: crate::rows::Pane,
    /// Lines that fit, written by the renderer each frame.
    pub viewport_lines: usize,
    /// Cells of text this window has across, gutter already taken out — written
    /// by the renderer each frame, exactly as `viewport_lines` is and for the
    /// same reason: only the renderer knows how wide a cell is in pixels or how
    /// many digits the line numbers claimed. It is what makes a *visual* line a
    /// thing core can reason about, and `0` means "nothing has drawn this window
    /// yet", which every reader treats as "no wrapping".
    pub wrap_cols: usize,
    /// Magnification for *this pane*, as a percentage of the body size — one of
    /// [`ZOOM_STEPS`], and 100 for a window nobody has zoomed.
    ///
    /// Per window and not per frame, because the reason to magnify is a
    /// *document* rather than a display: reading a paper beside the code you are
    /// writing about it wants one pane larger and the other exactly as it was.
    ///
    /// It rides *on top of* `settings.font_size`, which stays the size of text
    /// everywhere — a window's zoom is a multiplier, so a config that sets a
    /// font size still sets it and every unzoomed pane still obeys it.
    ///
    /// A percentage from a fixed set rather than a free point size, for the same
    /// reason the renderer's `SCALE_STEPS` is a fixed set: the face cache is
    /// keyed by size and its bound *is* the number of sizes that can exist.
    /// These are those same four steps, so a zoomed window opens no face a
    /// heading had not already opened.
    pub zoom: u16,
}

/// The magnifications a window may be at, as percentages of the body size.
///
/// Deliberately the same list as the renderer's `SCALE_STEPS`, and the two have
/// to stay equal: every entry here is a font size the face cache must be able to
/// hold, and that cache is bounded by exactly that list's length.
pub const ZOOM_STEPS: [u16; 4] = [100, 125, 150, 200];

/// The step `by` places from `zoom`, clamped to the ends of [`ZOOM_STEPS`].
///
/// Clamped rather than wrapped: pressing `M--` at the smallest size should do
/// nothing, not jump to the largest.
pub fn zoom_step(zoom: u16, by: i32) -> u16 {
    let at = ZOOM_STEPS.iter().position(|&z| z == zoom).unwrap_or(0) as i32;
    let want = (at + by).clamp(0, ZOOM_STEPS.len() as i32 - 1) as usize;
    ZOOM_STEPS[want]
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

/// An OS window holding a tree of editor windows.
pub struct Frame {
    pub windows: Vec<Window>,
    pub layout: Layout,
    /// The windows that are not in `layout`, lowest first.
    pub floats: Vec<Float>,
    pub current: WindowId,
    /// The window drawn over the whole frame for now, wherever its place is. It
    /// hides the tree, so it lasts until a window of the tree has the keyboard.
    pub full: Option<WindowId>,
    /// The window of the tree that had focus last: what a float is over, where
    /// focus goes when it closes, and what a split made from one splits.
    under: WindowId,
    next_id: WindowId,
    /// Where the last float was put, and so where the next one opens.
    last_float: [f32; 4],
    /// Height of a float's title bar, written by the renderer each frame. Every
    /// other distance here is counted in it, which is what makes an edge as easy
    /// to take hold of on a display with twice the pixels.
    pub title_h: i32,
    /// The pixels the windows are in, written with it: a command from the
    /// keyboard comes with no area of its own.
    pub area: Rect,
    /// Where the window being dragged would go if it were let go of now, and the
    /// rectangle it would have there.
    pub snapping: Option<(Dock, Rect)>,
    /// The title bar button under the pointer.
    pub hover: Option<(WindowId, Button)>,
    /// How everything was when the keyboard took the current window in hand.
    pub in_hand: Option<Placement>,
}

impl Frame {
    pub fn new(buffer: BufferId) -> Self {
        Self {
            windows: vec![Window {
                id: 0,
                buffer,
                cursor: 0,
                scroll: 0,
                scroll_row: 0,
                scroll_px: (0, 0, 0),
                pane: Default::default(),
                viewport_lines: 24,
                wrap_cols: 0,
                zoom: 100,
            }],
            layout: Layout::Leaf(0),
            floats: Vec::new(),
            current: 0,
            full: None,
            under: 0,
            next_id: 1,
            last_float: FLOAT_AT,
            title_h: 24,
            area: Rect::new(0, 0, 1100, 760),
            snapping: None,
            hover: None,
            in_hand: None,
        }
    }

    /// A frame put back together from its windows and their tree — what
    /// restoring a session needs, since [`Frame::split`] can only grow a tree
    /// one half-and-half at a time and the saved one has its own ratios.
    ///
    /// The caller promises every leaf and every float names one of `windows`;
    /// the next id is taken past the largest, so a later split cannot reuse one.
    pub fn from_parts(
        windows: Vec<Window>,
        layout: Layout,
        floats: Vec<Float>,
        current: WindowId,
        full: Option<WindowId>,
    ) -> Self {
        let next_id = windows.iter().map(|w| w.id + 1).max().unwrap_or(0);
        let under = match leaves(&layout).contains(&current) {
            true => current,
            false => first_leaf(&layout),
        };
        let last_float = floats.last().map_or(FLOAT_AT, |f| f.at);
        let full = full.filter(|id| windows.iter().any(|w| w.id == *id));
        Self { windows, layout, floats, current, full, under, next_id, last_float, ..Self::new(0) }
    }

    pub fn window(&self, id: WindowId) -> Option<&Window> {
        self.windows.iter().find(|w| w.id == id)
    }

    pub fn window_mut(&mut self, id: WindowId) -> Option<&mut Window> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    pub fn current_window(&self) -> &Window {
        self.window(self.current).unwrap_or(&self.windows[0])
    }

    pub fn current_window_mut(&mut self) -> &mut Window {
        let id = self.current;
        match self.windows.iter().position(|w| w.id == id) {
            Some(i) => &mut self.windows[i],
            None => &mut self.windows[0],
        }
    }

    /// Split the current window, the new one showing the same buffer at the
    /// same position, and focus it — the vim behaviour. From a float it is the
    /// window underneath that is split.
    pub fn split(&mut self, dir: Split) -> WindowId {
        let id = self.another();
        replace_leaf(&mut self.layout, self.under, |leaf| Layout::Split {
            dir,
            ratio: 0.5,
            first: Box::new(leaf),
            second: Box::new(Layout::Leaf(id)),
        });
        self.focus(id);
        id
    }

    /// A second window on what the current one shows, not yet put anywhere.
    fn another(&mut self) -> WindowId {
        let current = self.current_window().clone();
        let id = self.next_id;
        self.next_id += 1;
        self.windows.push(Window {
            id,
            buffer: current.buffer,
            cursor: current.cursor,
            scroll: current.scroll,
            scroll_row: current.scroll_row,
            scroll_px: current.scroll_px,
            pane: current.pane,
            viewport_lines: current.viewport_lines,
            wrap_cols: current.wrap_cols,
            // A split inherits the zoom, so `C-<ret>` beside a magnified pane
            // gives you two of that size rather than one of each.
            zoom: current.zoom,
        });
        id
    }

    /// Close the current window; its sibling subtree takes the space. The last
    /// window in a frame cannot be closed — a frame always shows something.
    pub fn close_current(&mut self) -> bool {
        self.close(self.current)
    }

    pub fn close(&mut self, gone: WindowId) -> bool {
        if self.is_floating(gone) {
            self.floats.retain(|f| f.window != gone);
        } else if !remove_leaf(&mut self.layout, gone) {
            // The whole tree is this window. A float can have its place.
            let Some(top) = self.floats.pop() else { return false };
            self.layout = Layout::Leaf(top.window);
        }
        self.windows.retain(|w| w.id != gone);
        self.full = self.full.filter(|id| *id != gone);
        self.hover = None;
        if self.window(self.under).is_none() || self.is_floating(self.under) {
            self.under = first_leaf(&self.layout);
        }
        if self.current == gone {
            self.focus(self.full.unwrap_or(self.under));
        }
        true
    }

    /// Every window, the tree's in its order and then the floats. By id and not
    /// by height: focusing a float raises it, and a cycle over an order that
    /// each step changes misses some of them.
    fn order(&self) -> Vec<WindowId> {
        let mut floats: Vec<WindowId> = self.floats.iter().map(|f| f.window).collect();
        floats.sort_unstable();
        let mut order = leaves(&self.layout);
        order.extend(floats);
        order
    }

    /// Focus the next window in tree order, wrapping.
    pub fn focus_next(&mut self) {
        let order = self.order();
        let at = order.iter().position(|&id| id == self.current).unwrap_or(0);
        self.focus(order[(at + 1) % order.len()]);
    }

    /// Focus a window, raising it when it floats. One of the tree's cannot be
    /// seen under a window that is over the whole frame, so that one goes back.
    pub fn focus(&mut self, id: WindowId) {
        if self.window(id).is_none() {
            return;
        }
        if id != self.current {
            self.in_hand = None;
        }
        self.current = id;
        match self.floats.iter().position(|f| f.window == id) {
            Some(i) => self.floats[i..].rotate_left(1),
            None => {
                self.under = id;
                self.full = self.full.filter(|full| *full == id);
            }
        }
    }

    // --- floats -----------------------------------------------------------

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
            Some(home) => self.lift(id, home),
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

    fn lift(&mut self, window: WindowId, home: impl Into<Option<Home>>) {
        let mut at = self.last_float;
        // Not exactly over another, or there would seem to be one. Counted, since
        // one as big as the frame has nowhere else to be.
        for _ in 0..self.floats.len() {
            if self.floats.iter().any(|f| f.at == at) {
                at = [(at[0] + 0.03) % (1.0 - at[2]).max(0.03), (at[1] + 0.03) % (1.0 - at[3]).max(0.03), at[2], at[3]];
            }
        }
        self.floats.push(Float { window, at, home: home.into() });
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
    /// windows than there are: one opened or closed since.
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
        self.under = match leaves(&self.layout).contains(&self.current) {
            true => self.current,
            false => first_leaf(&self.layout),
        };
    }

    // --- docking ----------------------------------------------------------

    /// How everything would be with window `id` let go of at `to`: `before` is
    /// how it was when it was taken hold of, which is what two windows trading
    /// places trade. `None` where some pane would be left with less than
    /// [`Frame::least`], or for the only one in the tree.
    fn docked(&self, id: WindowId, to: Dock, before: &Placement, area: Rect) -> Option<Placement> {
        if let Dock::Pane(other, (0, 0)) = to {
            let mut p = before.clone();
            p.trade(id, other);
            return Some(Placement { full: None, ..p });
        }
        let mut p = Placement { full: None, ..self.placement() };
        if self.is_floating(id) {
            p.floats.retain(|f| f.window != id);
        } else if !remove_leaf(&mut p.layout, id) {
            return None;
        }
        match to {
            Dock::Frame(side) => p.layout = snapped(&p.layout, id, side),
            Dock::Pane(other, side) => replace_leaf(&mut p.layout, other, |leaf| beside(leaf, id, side)),
        }
        let (w, h) = least_of(&p.layout, self.least());
        (w <= area.w && h <= area.h).then_some(p)
    }

    /// The side or corner of `area` the pointer is at: within a few pixels of it,
    /// or past it. One rule for all four sides, and narrow, because a title bar
    /// is dragged *near* the top, and a window to near every other side, by
    /// people who only want it there. The pointer can always go past the edge.
    fn snap_at(&self, area: Rect, x: i32, y: i32) -> Option<Snap> {
        let near = |v: i32, lo: i32, len: i32, m: i32| {
            i32::from(v >= lo + len - m) - i32::from(v < lo + m)
        };
        let (edge, reach) = (self.edge(), self.title_h * 4);
        let side = (near(x, area.x, area.w, edge), near(y, area.y, area.h, edge));
        // A corner is reached from along either of its sides.
        let corner = (
            near(x, area.x, area.w, reach.min(area.w / 4)),
            near(y, area.y, area.h, reach.min(area.h / 4)),
        );
        match (side, corner) {
            ((0, 0), _) => None,
            (_, (x, y)) if x != 0 && y != 0 => Some(corner),
            _ => Some(side),
        }
    }

    /// Where a window let go of at the pointer would go: a side or corner of the
    /// frame, always, and with `panes` a side or the middle of the pane there.
    fn dock_at(&self, id: WindowId, area: Rect, (x, y): (i32, i32), panes: bool) -> Option<Dock> {
        if let Some(to) = self.snap_at(area, x, y) {
            return Some(Dock::Frame(to));
        }
        let under = |p: &Pane| {
            // Its half of the divider too, so that crossing one offers no less.
            let r = p.rect;
            p.window != id && Rect::new(r.x, r.y, r.w + DIVIDER, r.h + DIVIDER).contains(x, y)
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

    /// A size a float can have in `area`.
    fn sized(&self, w: i32, h: i32, area: Rect) -> (i32, i32) {
        let least = self.least();
        (w.max(least.0).min(area.w), h.max(least.1).min(area.h))
    }

    /// What is left of a float for its window.
    fn float_pane(&self, f: &Float, area: Rect) -> Pane {
        let r = self.float_rect(f, area);
        Pane {
            window: f.window,
            rect: Rect::new(r.x + 1, r.y + self.title_h, r.w - 2, r.h - self.title_h - 1),
        }
    }

    /// One button of the title bar of a float at `r`.
    pub fn button_rect(&self, r: Rect, button: Button) -> Rect {
        let i = BUTTONS.iter().position(|b| *b == button).unwrap_or(0) as i32;
        Rect::new(r.x + r.w - (i + 1) * self.title_h, r.y, self.title_h, self.title_h)
    }

    /// The float under a point, border included.
    fn float_at(&self, area: Rect, x: i32, y: i32) -> Option<&Float> {
        self.floats.iter().rev().find(|f| self.float_rect(f, area).contains(x, y))
    }

    /// The part of a float to take hold of under a point.
    pub fn grip_at(&self, area: Rect, x: i32, y: i32) -> Option<(WindowId, Grip)> {
        let edge = self.edge();
        for f in self.floats.iter().rev() {
            let r = self.float_rect(f, area);
            // One over the whole frame has the frame's edges, and those are not its.
            let m = if self.full == Some(f.window) { 0 } else { edge };
            if !Rect::new(r.x - m, r.y - m, r.w + 2 * m, r.h + 2 * m).contains(x, y) {
                continue;
            }
            // A corner reaches further along both of its edges.
            let side = |v: i32, lo: i32, len: i32, m: i32| i32::from(v >= lo + len - m) - i32::from(v < lo + m);
            let near = (side(x, r.x, r.w, m), side(y, r.y, r.h, m));
            let grip = match near {
                (0, 0) if y >= r.y + self.title_h => return None,
                (0, 0) => match BUTTONS.iter().find(|b| self.button_rect(r, **b).contains(x, y)) {
                    Some(b) => Grip::Button(*b),
                    None => Grip::Move,
                },
                (0, v) => Grip::Resize(side(x, r.x, r.w, m * 3), v),
                (h, _) => Grip::Resize(h, side(y, r.y, r.h, m * 3)),
            };
            return Some((f.window, grip));
        }
        None
    }

    /// Put a float at `r`, in pixels of `area`.
    pub fn place_float(&mut self, id: WindowId, r: Rect, area: Rect) {
        let share = |v: i32, of: i32| v as f32 / of.max(1) as f32;
        let at = [
            share(r.x - area.x, area.w),
            share(r.y - area.y, area.h),
            share(r.w, area.w),
            share(r.h, area.h),
        ];
        if let Some(f) = self.floats.iter_mut().find(|f| f.window == id) {
            f.at = at;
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
        let mut r = hold.rect;
        match hold.grip {
            Grip::Button(_) => return true,
            Grip::Move => {
                // Far enough that it cannot have been a click, once.
                if !hold.moved && dx.abs().max(dy.abs()) < self.title_h / 3 {
                    return true;
                }
                if !hold.moved && !self.pull_out(hold, area) {
                    return false;
                }
                r = hold.rect;
                r = kept_in(Rect::new(r.x + dx, r.y + dy, r.w, r.h), area);
                self.snapping = self.dock_at(hold.window, area, to, panes).and_then(|to| {
                    let p = self.docked(hold.window, to, &hold.before, area)?;
                    let at = self.tiles(&p.layout, area).into_iter().find(|p| p.window == hold.window)?;
                    Some((to, at.rect))
                });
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
                let least = self.least();
                (r.x, r.w) = edge(r.x, r.w, dx, h, least.0, area.x, area.x + area.w);
                (r.y, r.h) = edge(r.y, r.h, dy, v, least.1, area.y, area.y + area.h);
            }
        }
        hold.moved = true;
        self.place_float(hold.window, r, area);
        true
    }

    /// Make a window that is about to be moved one that can be: a pane is lifted
    /// out of the tree, and one over the whole frame gets its own size back. The
    /// pixel it is held by stays where it is in it. False for the only pane.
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
                self.floats.push(Float { window: id, at: FLOAT_AT, home: Some(home) });
                self.focus(id);
                let most = |v: i32| v * TORN / 4;
                (pane.rect.w.min(most(area.w)), (pane.rect.h + self.title_h).min(most(area.h)))
            }
        };
        let (w, h) = self.sized(size.0, size.1, area);
        let (r, (x, y)) = (hold.rect, hold.at);
        let across = (x - r.x) as f32 / r.w.max(1) as f32;
        let bottom = r.y + r.h;
        hold.rect = Rect::new(
            x - (across * w as f32).round() as i32,
            // By its title it hangs from the pointer, by its modeline it stands on it.
            if y - r.y <= bottom - y { r.y } else { bottom - h },
            w,
            h,
        );
        true
    }

    /// The button came up: a window over a place that offered to take it goes
    /// into it, and any other stays where it is.
    pub fn let_go(&mut self, hold: Hold, area: Rect) {
        if let Some((to, _)) = self.snapping.take() {
            if let Some(p) = self.docked(hold.window, to, &hold.before, area) {
                self.restore(p);
                self.focus(hold.window);
            }
        }
        self.settle(hold.window);
    }

    /// Put everything back to how it was when the window was taken hold of.
    pub fn call_off(&mut self, hold: Hold) {
        self.snapping = None;
        self.restore(hold.before);
    }

    // --- the keyboard -----------------------------------------------------

    /// Do `op` to the current window, or say why not.
    pub fn arrange(&mut self, op: Arrange) -> Result<(), &'static str> {
        let (id, area) = (self.current, self.area);
        match op {
            Arrange::Focus(to) => {
                let next = self.toward(id, to, true).ok_or("no window that way")?;
                self.focus(next);
            }
            Arrange::Dock(to) => {
                if self.layout == Layout::Leaf(id) {
                    return Err("this pane is the only one");
                }
                let p = self.docked(id, Dock::Frame(to), &self.placement(), area);
                self.restore(p.ok_or("no room for another pane there")?);
                self.focus(id);
            }
            Arrange::Nudge(dx, dy) => {
                self.full = None;
                if let Some(r) = self.floating_rect(id, area) {
                    let step = self.title_h * 2;
                    self.place_float(id, kept_in(Rect::new(r.x + dx * step, r.y + dy * step, r.w, r.h), area), area);
                    self.settle(id);
                } else {
                    let other = self.toward(id, (dx.signum(), dy.signum()), false).ok_or("no pane that way")?;
                    self.trade(id, other);
                }
            }
            Arrange::Size(dw, dh) => {
                self.full = None;
                let (dw, dh) = (dw * self.title_h, dh * self.title_h);
                if let Some(r) = self.floating_rect(id, area) {
                    let (w, h) = self.sized(r.w + dw, r.h + dh, area);
                    self.place_float(id, kept_in(Rect::new(r.x, r.y, w, h), area), area);
                    self.settle(id);
                } else {
                    self.widen(id, area, dw, dh)?;
                }
            }
            Arrange::Full if self.windows.len() == 1 => return Err("this window is the only one"),
            Arrange::Full => self.full = (self.full != Some(id)).then_some(id),
            Arrange::Swap => {
                let panes = leaves(&self.layout);
                let other = match panes.iter().position(|w| *w == id) {
                    Some(_) if panes.len() == 1 => return Err("this pane is the only one"),
                    Some(i) => panes[(i + 1) % panes.len()],
                    None => self.under,
                };
                self.trade(id, other);
            }
            Arrange::Balance => balance(&mut self.layout),
            Arrange::NextFloat => {
                let mut ids: Vec<_> = self.floats.iter().map(|f| f.window).collect();
                let top = *ids.last().ok_or("no window floats")?;
                ids.sort_unstable();
                self.focus(match ids.iter().position(|f| *f == id) {
                    Some(i) => ids[(i + 1) % ids.len()],
                    None => top,
                });
            }
            Arrange::Hand => self.in_hand = Some(self.placement()),
            Arrange::Done => self.in_hand = None,
            Arrange::CallOff => {
                if let Some(before) = self.in_hand.take() {
                    self.restore(before);
                }
            }
        }
        Ok(())
    }

    fn floating_rect(&self, id: WindowId, area: Rect) -> Option<Rect> {
        self.floats.iter().find(|f| f.window == id).map(|f| self.float_rect(f, area))
    }

    /// Two windows trade places, floating or not. Focus stays with the window.
    fn trade(&mut self, a: WindowId, b: WindowId) {
        let mut p = self.placement();
        p.trade(a, b);
        self.restore(Placement { full: None, ..p });
    }

    /// The nearest window that way. A pane's neighbours are panes and a float's
    /// are floats, and with `any` the other kind answers when there is none:
    /// panes lie edge to edge, so which is next is plain, and a float over two of
    /// them is next to neither.
    fn toward(&self, id: WindowId, (dx, dy): Snap, any: bool) -> Option<WindowId> {
        let all = self.places(self.area);
        let me = all.iter().find(|p| p.window == id)?.rect;
        let middle = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
        // How far it is that way, and how far aside of it.
        let score = |r: Rect, tiled: bool| {
            let ((x, y), (mx, my)) = (middle(r), middle(me));
            let along = (x - mx) * dx + (y - my) * dy;
            let gap = |a: i32, al: i32, b: i32, bl: i32| (b - (a + al)).max(a - (b + bl)).max(0);
            let aside = match dx {
                0 => gap(me.x, me.w, r.x, r.w),
                _ => gap(me.y, me.h, r.y, r.h),
            };
            let past = match (dx, dy) {
                (1, _) => r.x >= me.x + me.w,
                (-1, _) => r.x + r.w <= me.x,
                (_, 1) => r.y >= me.y + me.h,
                _ => r.y + r.h <= me.y,
            };
            (along > 0 && (past || !tiled)).then_some(along + 4 * aside)
        };
        let floating = self.is_floating(id);
        let nearest = |floats: bool| {
            let kind = all.iter().filter(|p| p.window != id && self.is_floating(p.window) == floats);
            kind.filter_map(|p| Some((score(p.rect, !floats && !floating)?, p.window))).min().map(|(_, w)| w)
        };
        nearest(floating).or_else(|| any.then(|| nearest(!floating)).flatten())
    }

    /// Give a pane more room, from the nearest divider that has any to give.
    fn widen(&mut self, id: WindowId, area: Rect, dw: i32, dh: i32) -> Result<(), &'static str> {
        let path = path_to(&self.layout, id).unwrap_or_default();
        let (dir, by) = if dw != 0 { (Split::Columns, dw) } else { (Split::Rows, dh) };
        let dividers = self.dividers(area);
        let near = dividers.iter().filter(|d| d.dir == dir && path.starts_with(&d.path));
        let d = near.max_by_key(|d| d.path.len()).ok_or("no pane beside it to give or take room")?;
        let by = if path[d.path.len()] == Side::First { by } else { -by };
        self.drag_divider(d, d.rect.x + by, d.rect.y + by);
        Ok(())
    }

    /// A label per window, in tree order, for ace-window style jumping.
    ///
    /// Home-row keys rather than digits: they are where your fingers already
    /// are, and digits are counts everywhere else in this editor.
    pub fn ace_labels(&self) -> Vec<(char, WindowId)> {
        const KEYS: &[char] = &['a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l'];
        self.order()
            .into_iter()
            .zip(KEYS.iter().copied())
            .map(|(id, key)| (key, id))
            .collect()
    }

    /// Every window's rectangle within `area` that is on screen: the tree's, and
    /// then the floats over them from the lowest up, so drawing them in order is
    /// right. What a window over the whole frame hides is left out.
    pub fn panes(&self, area: Rect) -> Vec<Pane> {
        let mut out = self.places(area);
        let tiles = out.len() - self.floats.len();
        if let Some(i) = out.iter().position(|p| Some(p.window) == self.full) {
            match i < tiles {
                true => out = std::iter::once(Pane { rect: area, ..out[i] }).chain(out.drain(tiles..)).collect(),
                false => drop(out.drain(..i)),
            }
        }
        out
    }

    /// The same with nothing left out: where each window is when none of them is
    /// over the whole frame, but for the float that is.
    pub fn places(&self, area: Rect) -> Vec<Pane> {
        let mut out = self.tiles(&self.layout, area);
        out.extend(self.floats.iter().map(|f| self.float_pane(f, area)));
        out
    }

    fn tiles(&self, layout: &Layout, area: Rect) -> Vec<Pane> {
        let mut out = Vec::new();
        collect_panes(layout, area, self.least(), &mut out);
        out
    }

    /// The least a pane or a float is given: twenty-odd columns by three lines
    /// and a modeline.
    fn least(&self) -> (i32, i32) {
        (self.title_h * 8, self.title_h * 4)
    }

    /// The pane under a point: the topmost, and none on a float's title bar.
    pub fn pane_at(&self, area: Rect, x: i32, y: i32) -> Option<Pane> {
        if let Some(f) = self.float_at(area, x, y) {
            return Some(self.float_pane(f, area)).filter(|p| p.rect.contains(x, y));
        }
        self.panes(area).into_iter().find(|p| p.rect.contains(x, y))
    }

    /// Every divider within `area`, for drawing and for mouse hit-testing. None
    /// while a window is over all of them.
    pub fn dividers(&self, area: Rect) -> Vec<Divider> {
        let mut out = Vec::new();
        if self.full.is_none() {
            collect_dividers(&self.layout, area, self.least(), &mut Vec::new(), &mut out);
        }
        out
    }

    /// The window under a point, if any.
    pub fn window_at(&self, area: Rect, x: i32, y: i32) -> Option<WindowId> {
        self.pane_at(area, x, y).map(|p| p.window)
    }

    /// The divider under a point, or within a few pixels of one.
    pub fn divider_at(&self, area: Rect, x: i32, y: i32) -> Option<Divider> {
        if self.float_at(area, x, y).is_some() {
            return None;
        }
        let m = (self.title_h / 6).max(DIVIDER);
        self.dividers(area).into_iter().find(|d| {
            let grab = match d.dir {
                Split::Columns => Rect::new(d.rect.x - m, d.rect.y, d.rect.w + m * 2, d.rect.h),
                Split::Rows => Rect::new(d.rect.x, d.rect.y - m, d.rect.w, d.rect.h + m * 2),
            };
            grab.contains(x, y)
        })
    }

    /// Move the split addressed by `path` so its divider lands on a pixel.
    pub fn drag_divider(&mut self, divider: &Divider, x: i32, y: i32) {
        let area = divider.area;
        let ratio = match divider.dir {
            Split::Columns if area.w > 0 => (x - area.x) as f32 / area.w as f32,
            Split::Rows if area.h > 0 => (y - area.y) as f32 / area.h as f32,
            _ => return,
        };
        self.set_ratio(&divider.path, ratio);
    }

    pub fn set_ratio(&mut self, path: &[Side], ratio: f32) {
        let mut node = &mut self.layout;
        for step in path {
            let Layout::Split { first, second, .. } = node else {
                return;
            };
            node = match step {
                Side::First => first,
                Side::Second => second,
            };
        }
        if let Layout::Split { ratio: r, .. } = node {
            *r = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
        }
    }
}

// --- tree helpers ---------------------------------------------------------

pub(crate) fn leaves(node: &Layout) -> Vec<WindowId> {
    match node {
        Layout::Leaf(id) => vec![*id],
        Layout::Split { first, second, .. } => {
            let mut v = leaves(first);
            v.extend(leaves(second));
            v
        }
    }
}

fn first_leaf(node: &Layout) -> WindowId {
    match node {
        Layout::Leaf(id) => *id,
        Layout::Split { first, .. } => first_leaf(first),
    }
}

/// Swap the leaf holding `id` for whatever `make` builds from it.
fn replace_leaf(node: &mut Layout, id: WindowId, make: impl FnOnce(Layout) -> Layout) {
    match node {
        Layout::Leaf(found) if *found == id => {
            let leaf = Layout::Leaf(id);
            *node = make(leaf);
        }
        Layout::Leaf(_) => {}
        Layout::Split { first, second, .. } => {
            // The closure is FnOnce, so try one side then the other by value.
            if leaves(first).contains(&id) {
                replace_leaf(first, id, make);
            } else {
                replace_leaf(second, id, make);
            }
        }
    }
}

/// `node` and a leaf for `id` in halves, the leaf on the side `to` names.
fn beside(node: Layout, id: WindowId, to: Snap) -> Layout {
    let dir = if to.0 != 0 { Split::Columns } else { Split::Rows };
    join(node, id, dir, to.0 < 0 || to.1 < 0, 0.5)
}

fn join(node: Layout, id: WindowId, dir: Split, first: bool, ratio: f32) -> Layout {
    let (a, b) = match first {
        true => (Layout::Leaf(id), node),
        false => (node, Layout::Leaf(id)),
    };
    Layout::Split { dir, ratio, first: Box::new(a), second: Box::new(b) }
}

/// `node` with a leaf for `id` added on the side or in the corner `to` names. A
/// side is half of the frame. A corner shares the window that is there: the half
/// of it on that side while it is as wide as the frame, and after that the
/// quarter in the corner itself.
fn snapped(node: &Layout, id: WindowId, to: Snap) -> Layout {
    if to.0 == 0 || to.1 == 0 {
        return beside(node.clone(), id, to);
    }
    // The pane in that corner. Any area big enough to tell them apart.
    let area = Rect::new(0, 0, 10_000, 10_000);
    let mut panes = Vec::new();
    collect_panes(node, area, (0, 0), &mut panes);
    let corner = (if to.0 < 0 { 0 } else { area.w - 1 }, if to.1 < 0 { 0 } else { area.h - 1 });
    let mut out = node.clone();
    if let Some(p) = panes.iter().find(|p| p.rect.contains(corner.0, corner.1)) {
        let to = if p.rect.w == area.w { (to.0, 0) } else { (0, to.1) };
        replace_leaf(&mut out, p.window, |leaf| beside(leaf, id, to));
    }
    out
}

/// What [`Home`] would bring the leaf holding `id` back to where it is.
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
    let here = leaves(node);
    let left: Vec<_> = home.map_or(vec![], |h| h.beside.iter().filter(|w| here.contains(w)).collect());
    let Some(home) = home.filter(|_| !left.is_empty()) else {
        *node = snapped(node, id, (1, 0));
        return;
    };
    // Beside the smallest subtree with all of them in it.
    fn put(node: &mut Layout, left: &[&WindowId], id: WindowId, home: &Home) {
        let has = |n: &Layout| left.iter().all(|w| leaves(n).contains(w));
        match node {
            Layout::Split { first, .. } if has(first) => put(first, left, id, home),
            Layout::Split { second, .. } if has(second) => put(second, left, id, home),
            all => *all = join(all.clone(), id, home.dir, home.first, home.ratio),
        }
    }
    put(node, &left, id, home);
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

/// The least `node` can be drawn in with `unit` for every pane.
fn least_of(node: &Layout, unit: (i32, i32)) -> (i32, i32) {
    let Layout::Split { dir, first, second, .. } = node else { return unit };
    let (a, b) = (least_of(first, unit), least_of(second, unit));
    match dir {
        Split::Columns => (a.0 + DIVIDER + b.0, a.1.max(b.1)),
        Split::Rows => (a.0.max(b.0), a.1 + DIVIDER + b.1),
    }
}

/// Drop the leaf holding `id`, collapsing its parent into the sibling.
fn remove_leaf(node: &mut Layout, id: WindowId) -> bool {
    let Layout::Split { first, second, .. } = node else {
        return false; // a lone leaf: nothing to collapse into
    };
    let keep = match (first.as_ref(), second.as_ref()) {
        (Layout::Leaf(a), _) if *a == id => Some(second.as_ref().clone()),
        (_, Layout::Leaf(b)) if *b == id => Some(first.as_ref().clone()),
        _ => None,
    };
    match keep {
        Some(sibling) => {
            *node = sibling;
            true
        }
        None => remove_leaf(first, id) || remove_leaf(second, id),
    }
}

/// Split `area` into the two child rectangles, leaving [`DIVIDER`] between.
/// `ratio` is a wish: neither side gets less than `least` says it needs, and
/// where there is not room for both they share in proportion to it.
fn halves(area: Rect, dir: Split, ratio: f32, least: (i32, i32)) -> (Rect, Rect, Rect) {
    let ratio = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
    let usable = match dir {
        Split::Columns => (area.w - DIVIDER).max(0),
        Split::Rows => (area.h - DIVIDER).max(0),
    };
    let (lo, hi) = least;
    let a = match lo + hi <= usable {
        true => ((usable as f32 * ratio).round() as i32).clamp(lo, usable - hi),
        false => (usable as f32 * lo as f32 / (lo + hi) as f32).round() as i32,
    };
    match dir {
        Split::Columns => (
            Rect::new(area.x, area.y, a, area.h),
            Rect::new(area.x + a + DIVIDER, area.y, usable - a, area.h),
            Rect::new(area.x + a, area.y, DIVIDER, area.h),
        ),
        Split::Rows => (
            Rect::new(area.x, area.y, area.w, a),
            Rect::new(area.x, area.y + a + DIVIDER, area.w, usable - a),
            Rect::new(area.x, area.y + a, area.w, DIVIDER),
        ),
    }
}

/// What each child of a split has to have along it, with `unit` for a pane.
fn needs(dir: Split, first: &Layout, second: &Layout, unit: (i32, i32)) -> (i32, i32) {
    let along = |n| match dir {
        Split::Columns => least_of(n, unit).0,
        Split::Rows => least_of(n, unit).1,
    };
    (along(first), along(second))
}

fn collect_panes(node: &Layout, area: Rect, unit: (i32, i32), out: &mut Vec<Pane>) {
    match node {
        Layout::Leaf(id) => out.push(Pane {
            window: *id,
            rect: area,
        }),
        Layout::Split {
            dir,
            ratio,
            first,
            second,
        } => {
            let (a, b, _) = halves(area, *dir, *ratio, needs(*dir, first, second, unit));
            collect_panes(first, a, unit, out);
            collect_panes(second, b, unit, out);
        }
    }
}

fn collect_dividers(node: &Layout, area: Rect, unit: (i32, i32), path: &mut Vec<Side>, out: &mut Vec<Divider>) {
    let Layout::Split {
        dir,
        ratio,
        first,
        second,
    } = node
    else {
        return;
    };
    let (a, b, bar) = halves(area, *dir, *ratio, needs(*dir, first, second, unit));
    out.push(Divider {
        rect: bar,
        dir: *dir,
        path: path.clone(),
        area,
    });
    path.push(Side::First);
    collect_dividers(first, a, unit, path, out);
    path.pop();
    path.push(Side::Second);
    collect_dividers(second, b, unit, path, out);
    path.pop();
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        x: 0,
        y: 0,
        w: 1000,
        h: 600,
    };

    #[test]
    fn one_window_fills_the_frame() {
        let f = Frame::new(0);
        let panes = f.panes(AREA);
        assert_eq!(panes.len(), 1);
        assert_eq!(panes[0].rect, AREA);
        assert!(f.dividers(AREA).is_empty());
    }

    #[test]
    fn columns_put_windows_side_by_side() {
        let mut f = Frame::new(0);
        f.split(Split::Columns);
        let panes = f.panes(AREA);
        assert_eq!(panes.len(), 2);
        // same top and height, different x — side by side
        assert_eq!(panes[0].rect.y, panes[1].rect.y);
        assert_eq!(panes[0].rect.h, panes[1].rect.h);
        assert!(panes[0].rect.x < panes[1].rect.x);
        // and they tile the area exactly, divider included
        assert_eq!(
            panes[0].rect.w + panes[1].rect.w + DIVIDER,
            AREA.w
        );
    }

    #[test]
    fn rows_stack_windows() {
        let mut f = Frame::new(0);
        f.split(Split::Rows);
        let panes = f.panes(AREA);
        assert_eq!(panes[0].rect.x, panes[1].rect.x);
        assert_eq!(panes[0].rect.w, panes[1].rect.w);
        assert!(panes[0].rect.y < panes[1].rect.y);
        assert_eq!(panes[0].rect.h + panes[1].rect.h + DIVIDER, AREA.h);
    }

    #[test]
    fn a_split_shares_the_buffer_and_position() {
        let mut f = Frame::new(7);
        f.current_window_mut().cursor = 42;
        f.current_window_mut().scroll = 5;
        let new = f.split(Split::Columns);
        assert_eq!(f.window(new).unwrap().buffer, 7);
        assert_eq!(f.window(new).unwrap().cursor, 42);
        assert_eq!(f.window(new).unwrap().scroll, 5);
        // focus follows the new window
        assert_eq!(f.current, new);
    }

    #[test]
    fn nested_splits_tile_without_gaps_or_overlap() {
        let mut f = Frame::new(0);
        f.split(Split::Columns);
        f.split(Split::Rows);
        f.split(Split::Columns);
        let panes = f.panes(AREA);
        assert_eq!(panes.len(), 4);
        for (i, a) in panes.iter().enumerate() {
            for b in panes.iter().skip(i + 1) {
                let overlaps = a.rect.x < b.rect.x + b.rect.w
                    && b.rect.x < a.rect.x + a.rect.w
                    && a.rect.y < b.rect.y + b.rect.h
                    && b.rect.y < a.rect.y + a.rect.h;
                assert!(!overlaps, "{:?} overlaps {:?}", a.rect, b.rect);
            }
            assert!(a.rect.w >= 0 && a.rect.h >= 0);
        }
    }

    #[test]
    fn closing_a_window_gives_its_space_to_the_sibling() {
        let mut f = Frame::new(0);
        f.split(Split::Columns);
        assert!(f.close_current());
        let panes = f.panes(AREA);
        assert_eq!(panes.len(), 1);
        assert_eq!(panes[0].rect, AREA);
        // the last window cannot be closed
        assert!(!f.close_current());
        assert_eq!(f.windows.len(), 1);
    }

    #[test]
    fn focus_cycles_through_every_window() {
        let mut f = Frame::new(0);
        f.split(Split::Columns);
        f.split(Split::Rows);
        let start = f.current;
        let mut seen = vec![start];
        for _ in 0..2 {
            f.focus_next();
            seen.push(f.current);
        }
        let mut distinct = seen.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(distinct.len(), 3, "every window is reachable: {seen:?}");
        // one more step wraps back to where the cycle started
        f.focus_next();
        assert_eq!(f.current, start);
    }

    #[test]
    fn dividers_sit_between_panes_and_are_grabbable() {
        let mut f = Frame::new(0);
        f.split(Split::Columns);
        let d = &f.dividers(AREA)[0];
        assert_eq!(d.dir, Split::Columns);
        let panes = f.panes(AREA);
        assert_eq!(d.rect.x, panes[0].rect.x + panes[0].rect.w);
        // grabbable slightly off-center, which is what makes it usable
        assert!(f.divider_at(AREA, d.rect.x + 1, 300).is_some());
        assert!(f.divider_at(AREA, d.rect.x - 2, 300).is_some());
        assert!(f.divider_at(AREA, 10, 300).is_none());
    }

    #[test]
    fn dragging_a_divider_moves_the_boundary() {
        let mut f = Frame::new(0);
        f.split(Split::Columns);
        let d = f.dividers(AREA)[0].clone();
        f.drag_divider(&d, 250, 300);
        let panes = f.panes(AREA);
        assert!((panes[0].rect.w - 250).abs() <= DIVIDER);

        // and it cannot be dragged off the edge
        f.drag_divider(&d, -500, 300);
        assert!(f.panes(AREA)[0].rect.w > 0);
        f.drag_divider(&d, 99_999, 300);
        assert!(f.panes(AREA)[1].rect.w > 0);
    }

    #[test]
    fn dragging_an_inner_divider_leaves_the_outer_one_alone() {
        let mut f = Frame::new(0);
        f.split(Split::Columns); // outer
        f.split(Split::Rows); // inner, inside the right column
        let dividers = f.dividers(AREA);
        assert_eq!(dividers.len(), 2);
        let outer_before = f.panes(AREA)[0].rect.w;

        let inner = dividers.iter().find(|d| d.dir == Split::Rows).unwrap().clone();
        f.drag_divider(&inner, inner.rect.x, 150);
        assert_eq!(f.panes(AREA)[0].rect.w, outer_before);
    }

    #[test]
    fn window_at_finds_the_pane_under_the_mouse() {
        let mut f = Frame::new(0);
        let left = f.current;
        let right = f.split(Split::Columns);
        assert_eq!(f.window_at(AREA, 10, 10), Some(left));
        assert_eq!(f.window_at(AREA, 990, 10), Some(right));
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
        let mut f = Frame::new(0);
        let id = f.open_float();
        let rect = |f: &Frame| f.float_rect(&f.floats[0], AREA);
        let r = rect(&f);
        let title = (r.x + 50, r.y + 12);
        assert_eq!(f.grip_at(AREA, title.0, title.1), Some((id, Grip::Move)));
        f.drag_float(id, Grip::Move, r, AREA, title, (title.0 - 100, title.1 + 20));
        assert_eq!(rect(&f), Rect::new(r.x - 100, r.y + 20, r.w, r.h));
        f.drag_float(id, Grip::Move, r, AREA, title, (-900, title.1));
        assert_eq!(rect(&f).x, 0, "it stays on the frame");

        f.place_float(id, r, AREA);
        let corner = (r.x + r.w, r.y + r.h);
        assert_eq!(f.grip_at(AREA, corner.0, corner.1), Some((id, Grip::Resize(1, 1))));
        f.drag_float(id, Grip::Resize(1, 1), r, AREA, corner, (corner.0 - 60, corner.1 - 40));
        assert_eq!(rect(&f), Rect::new(r.x, r.y, r.w - 60, r.h - 40));
        f.drag_float(id, Grip::Resize(-1, 0), r, AREA, (r.x, 200), (r.x + 30, 200));
        assert_eq!(rect(&f), Rect::new(r.x + 30, r.y, r.w - 30, r.h), "the far edge stays put");
        f.drag_float(id, Grip::Resize(-1, 0), r, AREA, (r.x, 200), (5000, 200));
        assert!(rect(&f).w >= 8 * f.title_h);
        assert_eq!(f.grip_at(AREA, r.x + r.w / 2, r.y + r.h / 2), None, "its text is not a handle");
    }

    #[test]
    fn a_float_dropped_at_a_side_or_a_corner_joins_the_tree() {
        let drop = |f: &mut Frame, id, x, y| {
            let r = f.float_rect(&f.floats[0], AREA);
            f.drag_float(id, Grip::Move, r, AREA, (r.x + 50, r.y + 5), (x, y));
            let shown = f.snapping.map(|(id, to)| f.snap_rect(id, to, AREA));
            f.drop_float();
            let got = f.panes(AREA).iter().find(|p| p.window == id).unwrap().rect;
            assert!(shown.is_none_or(|s| s == got), "the preview is where it goes");
            got
        };
        // One window: any corner on the right is the right half.
        let mut f = Frame::new(0);
        let a = f.open_float();
        let got = drop(&mut f, a, 995, 5);
        assert_eq!((got.x + got.w, got.y, got.h), (1000, 0, 600));
        assert!(f.floats.is_empty());
        // Two columns: the corner is the corner.
        let b = f.open_float();
        let got = drop(&mut f, b, 999, 599);
        assert_eq!((got.x + got.w, got.y + got.h), (1000, 600));
        assert!(got.w < 501 && got.h < 301, "{got:?}");
        // A side is half of everything.
        let c = f.open_float();
        let got = drop(&mut f, c, 2, 300);
        assert_eq!((got.x, got.y, got.h), (0, 0, 600));
        // Anywhere else it goes on floating.
        let d = f.open_float();
        drop(&mut f, d, 500, 300);
        assert!(f.is_floating(d));
        // And back out of the tree.
        f.float(a);
        assert!(f.is_floating(a));
        assert_eq!(f.panes(AREA).len(), 5);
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
    fn a_tiny_frame_never_produces_negative_rectangles() {
        let mut f = Frame::new(0);
        f.split(Split::Columns);
        f.split(Split::Rows);
        for area in [
            Rect::new(0, 0, 0, 0),
            Rect::new(0, 0, 1, 1),
            Rect::new(0, 0, DIVIDER, DIVIDER),
            Rect::new(0, 0, 20, 8),
        ] {
            for p in f.panes(area) {
                assert!(p.rect.w >= 0 && p.rect.h >= 0, "{:?} from {area:?}", p.rect);
            }
        }
    }
}

#[cfg(test)]
mod zoom_tests {
    use super::*;

    /// Clamped at both ends rather than wrapped: `M--` at the smallest size
    /// should do nothing, not jump to the largest.
    #[test]
    fn zoom_steps_through_the_set_and_stops_at_its_ends() {
        assert_eq!(zoom_step(100, 1), 125);
        assert_eq!(zoom_step(125, 1), 150);
        assert_eq!(zoom_step(150, 1), 200);
        assert_eq!(zoom_step(200, 1), 200, "no wrap at the top");
        assert_eq!(zoom_step(200, -1), 150);
        assert_eq!(zoom_step(100, -1), 100, "nor at the bottom");
        // A value from nowhere — a config writing the field by hand — reads as
        // the first step rather than panicking on a missing index.
        assert_eq!(zoom_step(137, 1), 125);
    }

    /// A split inherits the zoom, so `C-<ret>` beside a magnified pane gives
    /// two of that size rather than one of each.
    #[test]
    fn a_split_inherits_the_zoom() {
        let mut f = Frame::new(0);
        f.current_window_mut().zoom = 150;
        let id = f.split(Split::Columns);
        assert_eq!(f.window(id).unwrap().zoom, 150);
    }
}

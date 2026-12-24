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
//! is the same window on the same buffer either way — [`Frame::float`] and
//! [`Frame::snap`] move one between the two — so nothing that works in a split
//! has to be taught about floats.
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Float {
    pub window: WindowId,
    pub at: [f32; 4],
}

/// Where a float opens the first time: over the right half, clear of the edges.
const FLOAT_AT: [f32; 4] = [0.48, 0.1, 0.48, 0.78];
/// How near a float's edge the pointer has to be to take hold of it.
const EDGE: i32 = 7;

/// The part of a float under the pointer that does something when pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// The title bar.
    Move,
    /// Which edges come along: -1 is left or top, 1 is right or bottom.
    Resize(i32, i32),
    Close,
}

/// The side or corner of the frame a dragged float would tile itself into, as
/// the direction it is in: `(-1, 0)` is the left side, `(1, -1)` the corner at
/// the top right.
pub type Snap = (i32, i32);

/// Which part of a buffer a pane shows, and how much of it fits.
///
/// One value and not six fields, because it is kept twice: the focused window's
/// is the live one, on [`Editor`](crate::Editor), and every window parks its own.
/// Copying the fields one by one is how a pane given another buffer kept its row
/// offset into a line of the old one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// First visible line.
    pub scroll: usize,
    /// Display rows of line `scroll` above the pane's top edge: the view may
    /// start partway down a wrapped line, a heading or a figure — the only way a
    /// match deep in a line taller than the pane can be shown at all, and what
    /// lets the wheel move through a picture smoothly. See `rows.rs`.
    pub scroll_row: usize,
    /// Pixels of the top row above the pane's edge, as `(scroll, scroll_row,
    /// px)`: it counts only while the view is still at the position it was set
    /// for, so whatever else moves the view voids it without having to know it
    /// exists. Read it through [`sub_row_px`](crate::rows::sub_row_px).
    pub scroll_px: (usize, usize, i32),
    /// The pane as the renderer last measured it, which it does every frame, as
    /// it does the two below. See [`Pane`](crate::rows::Pane).
    pub pane: crate::rows::Pane,
    /// Lines that fit.
    pub viewport_lines: usize,
    /// Cells of text the pane has across, gutter already taken out. A *visual*
    /// line is a row of cells, and how many cells fit is a fact about a font and
    /// a pane that core cannot possibly know.
    ///
    /// This is the entire channel by which layout reaches the command loop. `0`
    /// means nothing has drawn yet, which every reader takes as "no wrapping" —
    /// so a headless `Editor` (every test, every Lisp-only path) moves by buffer
    /// line exactly as it always did.
    pub wrap_cols: usize,
}

impl Default for Viewport {
    /// A pane nothing has drawn yet, at the top of its buffer.
    fn default() -> Self {
        Self {
            scroll: 0,
            scroll_row: 0,
            scroll_px: (0, 0, 0),
            pane: Default::default(),
            viewport_lines: 24,
            wrap_cols: 0,
        }
    }
}

impl Viewport {
    /// Put `line` at the top, whole. For whatever changes *what* is shown: rows
    /// into the line that was at the top mean nothing in another one.
    pub fn show_from(&mut self, line: usize) {
        self.scroll = line;
        self.scroll_row = 0;
    }
}

/// A viewport onto a buffer.
#[derive(Clone, Debug)]
pub struct Window {
    pub id: WindowId,
    pub buffer: BufferId,
    /// Cursor and scroll live here, not in the buffer: the same buffer shown in
    /// two windows has two cursors.
    pub cursor: usize,
    pub view: Viewport,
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

/// An OS window holding a tree of editor windows.
pub struct Frame {
    pub windows: Vec<Window>,
    pub layout: Layout,
    /// The windows that are not in `layout`, lowest first.
    pub floats: Vec<Float>,
    pub current: WindowId,
    /// The window of the tree that had focus last: what a float is over, where
    /// focus goes when it closes, and what a split made from one splits.
    under: WindowId,
    next_id: WindowId,
    /// Where the last float was put, and so where the next one opens.
    last_float: [f32; 4],
    /// Height of a float's title bar, written by the renderer each frame.
    pub title_h: i32,
    /// Where the float being dragged would go if it were let go of now.
    pub snapping: Option<(WindowId, Snap)>,
}

impl Frame {
    pub fn new(buffer: BufferId) -> Self {
        Self {
            windows: vec![Window {
                id: 0,
                buffer,
                cursor: 0,
                view: Viewport::default(),
                zoom: 100,
            }],
            layout: Layout::Leaf(0),
            floats: Vec::new(),
            current: 0,
            under: 0,
            next_id: 1,
            last_float: FLOAT_AT,
            title_h: 24,
            snapping: None,
        }
    }

    /// A frame put back together from its windows and their tree — what
    /// restoring a session needs, since [`Frame::split`] can only grow a tree
    /// one half-and-half at a time and the saved one has its own ratios.
    ///
    /// The caller promises every leaf and every float names one of `windows`;
    /// the next id is taken past the largest, so a later split cannot reuse one.
    pub fn from_parts(windows: Vec<Window>, layout: Layout, floats: Vec<Float>, current: WindowId) -> Self {
        let next_id = windows.iter().map(|w| w.id + 1).max().unwrap_or(0);
        let under = match leaves(&layout).contains(&current) {
            true => current,
            false => first_leaf(&layout),
        };
        let last_float = floats.last().map_or(FLOAT_AT, |f| f.at);
        Self { windows, layout, floats, current, under, next_id, last_float, title_h: 24, snapping: None }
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
            view: current.view,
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
        if self.window(self.under).is_none() {
            self.under = first_leaf(&self.layout);
        }
        if self.current == gone {
            self.current = self.under;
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

    /// Focus a window, raising it when it floats.
    pub fn focus(&mut self, id: WindowId) {
        if self.window(id).is_none() {
            return;
        }
        self.current = id;
        match self.floats.iter().position(|f| f.window == id) {
            Some(i) => self.floats[i..].rotate_left(1),
            None => self.under = id,
        }
    }

    // --- floats -----------------------------------------------------------

    pub fn is_floating(&self, id: WindowId) -> bool {
        self.floats.iter().any(|f| f.window == id)
    }

    /// Open a float on what the current window shows, and focus it.
    pub fn open_float(&mut self) -> WindowId {
        let id = self.another();
        self.lift(id);
        id
    }

    /// Take a window out of the tree and float it. The only one there is stays,
    /// with a float on the same buffer over it.
    pub fn float(&mut self, id: WindowId) {
        if self.is_floating(id) || self.window(id).is_none() {
            return;
        }
        if !remove_leaf(&mut self.layout, id) {
            self.open_float();
            return;
        }
        self.under = first_leaf(&self.layout);
        self.lift(id);
    }

    fn lift(&mut self, window: WindowId) {
        let mut at = self.last_float;
        // Not exactly over another, or there would seem to be one.
        while self.floats.iter().any(|f| f.at == at) {
            at = [(at[0] + 0.03) % (1.0 - at[2]).max(0.03), (at[1] + 0.03) % (1.0 - at[3]).max(0.03), at[2], at[3]];
        }
        self.floats.push(Float { window, at });
        self.current = window;
    }

    /// Put a float into the tree, on the side or in the corner `to` names. A
    /// side is half of the frame. A corner shares the window that is there: the
    /// half of it on that side while it is as wide as the frame, and after that
    /// the quarter in the corner itself.
    pub fn snap(&mut self, id: WindowId, to: Snap) {
        if self.is_floating(id) {
            self.floats.retain(|f| f.window != id);
            self.layout = snapped(&self.layout, id, to);
            self.focus(id);
        }
    }

    /// The rectangle a float would have after [`Frame::snap`].
    pub fn snap_rect(&self, id: WindowId, to: Snap, area: Rect) -> Rect {
        let mut panes = Vec::new();
        collect_panes(&snapped(&self.layout, id, to), area, &mut panes);
        panes.iter().find(|p| p.window == id).map_or(area, |p| p.rect)
    }

    /// The side or corner of `area` the pointer is at.
    pub fn snap_at(&self, area: Rect, x: i32, y: i32) -> Option<Snap> {
        let near = |v: i32, lo: i32, len: i32, m: i32| {
            i32::from(v >= lo + len - m) - i32::from(v < lo + m)
        };
        let (edge, corner) = (self.title_h, self.title_h * 4);
        let at = |m| (near(x, area.x, area.w, m), near(y, area.y, area.h, m));
        match (at(edge), at(corner)) {
            ((0, 0), _) => None,
            (_, c) if c.0 != 0 && c.1 != 0 => Some(c),
            // The top on its own is where a title bar gets dragged by accident.
            ((0, -1), _) if y >= area.y => None,
            (side, _) => Some(side),
        }
    }

    /// The whole of a float, title bar and border included.
    pub fn float_rect(&self, f: &Float, area: Rect) -> Rect {
        let px = |share: f32, of: i32| (share * of as f32).round() as i32;
        let w = px(f.at[2], area.w).max(self.title_h * 8).min(area.w);
        let h = px(f.at[3], area.h).max(self.title_h * 4).min(area.h);
        Rect::new(
            area.x + px(f.at[0], area.w).clamp(0, area.w - w),
            area.y + px(f.at[1], area.h).clamp(0, area.h - h),
            w,
            h,
        )
    }

    /// What is left of a float for its window.
    fn float_pane(&self, f: &Float, area: Rect) -> Pane {
        let r = self.float_rect(f, area);
        Pane {
            window: f.window,
            rect: Rect::new(r.x + 1, r.y + self.title_h, r.w - 2, r.h - self.title_h - 1),
        }
    }

    /// The float under a point, border included.
    fn float_at(&self, area: Rect, x: i32, y: i32) -> Option<&Float> {
        self.floats.iter().rev().find(|f| self.float_rect(f, area).contains(x, y))
    }

    /// The part of a float to take hold of under a point.
    pub fn grip_at(&self, area: Rect, x: i32, y: i32) -> Option<(WindowId, Grip)> {
        for f in self.floats.iter().rev() {
            let r = self.float_rect(f, area);
            if !Rect::new(r.x - EDGE, r.y - EDGE, r.w + 2 * EDGE, r.h + 2 * EDGE).contains(x, y) {
                continue;
            }
            // A corner reaches further along both of its edges.
            let side = |v: i32, lo: i32, len: i32, m: i32| i32::from(v >= lo + len - m) - i32::from(v < lo + m);
            let near = (side(x, r.x, r.w, EDGE), side(y, r.y, r.h, EDGE));
            let grip = match near {
                (0, 0) if y >= r.y + self.title_h => return None,
                (0, 0) if x >= r.x + r.w - self.title_h => Grip::Close,
                (0, 0) => Grip::Move,
                (0, v) => Grip::Resize(side(x, r.x, r.w, EDGE * 3), v),
                (h, _) => Grip::Resize(h, side(y, r.y, r.h, EDGE * 3)),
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
            self.last_float = at;
        }
    }

    /// A float that was at `from` when it was taken hold of at `(x0, y0)`, with
    /// the pointer now at `(x, y)`.
    #[allow(clippy::too_many_arguments)]
    pub fn drag_float(&mut self, id: WindowId, grip: Grip, from: Rect, area: Rect, (x0, y0): (i32, i32), (x, y): (i32, i32)) {
        let (dx, dy) = (x - x0, y - y0);
        let mut r = from;
        match grip {
            Grip::Close => return,
            Grip::Move => {
                r.x = (from.x + dx).clamp(area.x, (area.x + area.w - r.w).max(area.x));
                r.y = (from.y + dy).clamp(area.y, (area.y + area.h - r.h).max(area.y));
                self.snapping = self.snap_at(area, x, y).map(|s| (id, s));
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
                (r.x, r.w) = edge(from.x, from.w, dx, h, self.title_h * 8, area.x, area.x + area.w);
                (r.y, r.h) = edge(from.y, from.h, dy, v, self.title_h * 4, area.y, area.y + area.h);
            }
        }
        self.place_float(id, r, area);
    }

    /// The button came up: a float over a snap zone goes into it.
    pub fn drop_float(&mut self) {
        if let Some((id, to)) = self.snapping.take() {
            self.snap(id, to);
        }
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

    /// Every window's rectangle within `area`: the tree's, and then the floats
    /// over them from the lowest up, so drawing them in order is right.
    pub fn panes(&self, area: Rect) -> Vec<Pane> {
        let mut out = Vec::new();
        collect_panes(&self.layout, area, &mut out);
        out.extend(self.floats.iter().map(|f| self.float_pane(f, area)));
        out
    }

    /// The pane under a point: the topmost, and none on a float's title bar.
    pub fn pane_at(&self, area: Rect, x: i32, y: i32) -> Option<Pane> {
        if let Some(f) = self.float_at(area, x, y) {
            return Some(self.float_pane(f, area)).filter(|p| p.rect.contains(x, y));
        }
        self.panes(area).into_iter().find(|p| p.rect.contains(x, y))
    }

    /// Every divider within `area`, for drawing and for mouse hit-testing.
    pub fn dividers(&self, area: Rect) -> Vec<Divider> {
        let mut out = Vec::new();
        collect_dividers(&self.layout, area, &mut Vec::new(), &mut out);
        out
    }

    /// The window under a point, if any.
    pub fn window_at(&self, area: Rect, x: i32, y: i32) -> Option<WindowId> {
        self.pane_at(area, x, y).map(|p| p.window)
    }

    /// The divider under a point, within [`DIVIDER`] pixels.
    pub fn divider_at(&self, area: Rect, x: i32, y: i32) -> Option<Divider> {
        if self.float_at(area, x, y).is_some() {
            return None;
        }
        self.dividers(area).into_iter().find(|d| {
            let grab = match d.dir {
                Split::Columns => Rect::new(d.rect.x - DIVIDER, d.rect.y, d.rect.w + DIVIDER * 2, d.rect.h),
                Split::Rows => Rect::new(d.rect.x, d.rect.y - DIVIDER, d.rect.w, d.rect.h + DIVIDER * 2),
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

/// `node` with a leaf for `id` added on the side or in the corner `to` names.
fn snapped(node: &Layout, id: WindowId, to: Snap) -> Layout {
    let split = |dir, before: bool, other: Layout| {
        let (first, second) = match before {
            true => (Layout::Leaf(id), other),
            false => (other, Layout::Leaf(id)),
        };
        Layout::Split { dir, ratio: 0.5, first: Box::new(first), second: Box::new(second) }
    };
    match to {
        (0, y) => split(Split::Rows, y < 0, node.clone()),
        (x, 0) => split(Split::Columns, x < 0, node.clone()),
        (x, y) => {
            // The pane in that corner. Any area big enough to tell them apart.
            let area = Rect::new(0, 0, 10_000, 10_000);
            let mut panes = Vec::new();
            collect_panes(node, area, &mut panes);
            let corner = (if x < 0 { 0 } else { area.w - 1 }, if y < 0 { 0 } else { area.h - 1 });
            let mut out = node.clone();
            if let Some(p) = panes.iter().find(|p| p.rect.contains(corner.0, corner.1)) {
                let (dir, before) = match p.rect.w == area.w {
                    true => (Split::Columns, x < 0),
                    false => (Split::Rows, y < 0),
                };
                replace_leaf(&mut out, p.window, |leaf| split(dir, before, leaf));
            }
            out
        }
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
fn halves(area: Rect, dir: Split, ratio: f32) -> (Rect, Rect, Rect) {
    let ratio = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
    match dir {
        Split::Columns => {
            let usable = (area.w - DIVIDER).max(0);
            let a = (usable as f32 * ratio).round() as i32;
            (
                Rect::new(area.x, area.y, a, area.h),
                Rect::new(area.x + a + DIVIDER, area.y, usable - a, area.h),
                Rect::new(area.x + a, area.y, DIVIDER, area.h),
            )
        }
        Split::Rows => {
            let usable = (area.h - DIVIDER).max(0);
            let a = (usable as f32 * ratio).round() as i32;
            (
                Rect::new(area.x, area.y, area.w, a),
                Rect::new(area.x, area.y + a + DIVIDER, area.w, usable - a),
                Rect::new(area.x, area.y + a, area.w, DIVIDER),
            )
        }
    }
}

fn collect_panes(node: &Layout, area: Rect, out: &mut Vec<Pane>) {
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
            let (a, b, _) = halves(area, *dir, *ratio);
            collect_panes(first, a, out);
            collect_panes(second, b, out);
        }
    }
}

fn collect_dividers(node: &Layout, area: Rect, path: &mut Vec<Side>, out: &mut Vec<Divider>) {
    let Layout::Split {
        dir,
        ratio,
        first,
        second,
    } = node
    else {
        return;
    };
    let (a, b, bar) = halves(area, *dir, *ratio);
    out.push(Divider {
        rect: bar,
        dir: *dir,
        path: path.clone(),
        area,
    });
    path.push(Side::First);
    collect_dividers(first, a, path, out);
    path.pop();
    path.push(Side::Second);
    collect_dividers(second, b, path, out);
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
        f.current_window_mut().view.scroll = 5;
        let new = f.split(Split::Columns);
        assert_eq!(f.window(new).unwrap().buffer, 7);
        assert_eq!(f.window(new).unwrap().cursor, 42);
        assert_eq!(f.window(new).unwrap().view.scroll, 5);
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

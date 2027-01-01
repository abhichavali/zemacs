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
//! split has to be taught about floats. What moves a window, by the pointer or by
//! a key, is `frame/moving.rs`; the tree and its rectangles are here.
//!
//! The split directions are named after the *result* rather than the divider,
//! because "horizontal split" means opposite things in vim and Emacs:
//! [`Split::Columns`] puts windows side by side, [`Split::Rows`] stacks them.

mod moving;

pub use moving::{Arrange, Button, Dock, Float, Grip, Hold, Home, Placement, Snap, BUTTONS};
use moving::FLOAT_AT;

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

/// Smallest share of a split a divider can be dragged to. In all but a very large
/// frame [`Frame::least`] stops it first.
pub const MIN_RATIO: f32 = 0.08;
/// Divider thickness in pixels in a frame nothing has drawn. In one that has been
/// it is [`Frame::seam`].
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
    /// The window drawn over the whole frame for now, wherever its place is. It
    /// hides the tree, so it lasts until a window of the tree gets the keyboard.
    pub full: Option<WindowId>,
    /// The window of the tree that had focus last: what a float is over, where
    /// focus goes when it closes, and what a split made from one splits.
    under: WindowId,
    next_id: WindowId,
    /// Where the last float was put, and so where the next one opens.
    last_float: [f32; 4],
    /// Height of a float's title bar, written by the renderer each frame. The
    /// other distances a hand has to hit are counted in it, which is what makes
    /// an edge as easy to take hold of on a display with twice the pixels.
    pub title_h: i32,
    /// The pixels the windows are in, written with it: a command from the
    /// keyboard comes with no area of its own.
    pub area: Rect,
    /// How everything would be if the window being dragged were let go of now,
    /// and the rectangle it would have. `None` while it would just float.
    pub docking: Option<(Placement, Rect)>,
    /// Pixels between two panes, written with it: a hairline where they lie edge to
    /// edge, and the gap where each is a card of its own.
    pub seam: i32,
    /// How far inside a float its window starts, at the sides and the bottom:
    /// written with it too, since a rounded float keeps its window off its corners.
    pub rim: i32,
    /// What a pane has along its top with its name on, where the frame has one
    /// modeline for all of them: written with it as well, and 0 for none.
    pub head: i32,
    /// The title bar button under the pointer.
    pub hover: Option<(WindowId, Button)>,
    /// The divider under the pointer, or in hand: the route to its split.
    pub hover_divider: Option<Vec<Side>>,
    /// The open buffers this frame has a tab for, in the order they are drawn. See
    /// [`crate::tabs`].
    pub tabs: Vec<BufferId>,
    /// The tab under the pointer, and whether it is on the part that closes it.
    pub hover_tab: Option<(BufferId, bool)>,
}

/// What the arithmetic of a tree needs to know of the frame it is in: the least a
/// pane is given, and what goes between two of them.
#[derive(Clone, Copy)]
struct Unit {
    least: (i32, i32),
    seam: i32,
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
            full: None,
            under: 0,
            next_id: 1,
            last_float: FLOAT_AT,
            title_h: 24,
            area: Rect::new(0, 0, 1100, 760),
            docking: None,
            seam: DIVIDER,
            rim: 1,
            head: 0,
            hover: None,
            hover_divider: None,
            tabs: Vec::new(),
            hover_tab: None,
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
        Self { windows, layout, floats, current, under, next_id, last_float, ..Self::new(0) }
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

    /// Whether [`Frame::split`] would leave every pane a size that is of use.
    pub fn can_split(&self, dir: Split) -> bool {
        let mut after = self.layout.clone();
        let side = if dir == Split::Columns { (1, 0) } else { (0, 1) };
        replace_leaf(&mut after, self.under, |leaf| moving::beside(leaf, self.next_id, side));
        self.fits(&after, self.area)
    }

    /// Whether there is room in `area` for all of `layout`.
    fn fits(&self, layout: &Layout, area: Rect) -> bool {
        let (w, h) = least_of(layout, self.unit());
        w <= area.w && h <= area.h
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
        self.full = self.full.filter(|id| *id != gone);
        self.hover = None;
        if !leaves(&self.layout).contains(&self.under) {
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
        self.current = id;
        match self.floats.iter().position(|f| f.window == id) {
            Some(i) => self.floats[i..].rotate_left(1),
            None => {
                self.under = id;
                self.full = self.full.filter(|full| *full == id);
            }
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

    /// Every window's rectangle within `area` that is on screen: the tree's, and
    /// then the floats over them from the lowest up, so drawing them in order is
    /// right. What a window over the whole frame hides is left out.
    pub fn panes(&self, area: Rect) -> Vec<Pane> {
        let raised = self.floats.iter().position(|f| Some(f.window) == self.full);
        let mut out = match self.full {
            None => self.tiles(&self.layout, area).into_iter().map(|p| self.under_head(p)).collect(),
            Some(_) if raised.is_some() => Vec::new(),
            Some(window) => vec![Pane { window, rect: area }],
        };
        out.extend(self.floats[raised.unwrap_or(0)..].iter().map(|f| self.float_pane(f, area)));
        out
    }

    /// How much of a tile of this height its head takes. None of the only one, which
    /// the frame's modeline is about, and never so much that there is no pane.
    fn head_of(&self, h: i32) -> i32 {
        if matches!(self.layout, Layout::Leaf(_)) { 0 } else { self.head.min(h / 2).max(0) }
    }

    /// What is left of a tile for its window, under its head.
    fn under_head(&self, Pane { window, rect: r }: Pane) -> Pane {
        let head = self.head_of(r.h);
        Pane { window, rect: Rect::new(r.x, r.y + head, r.w, r.h - head) }
    }

    /// The heads over the panes of `area`, in the order of [`Frame::panes`]. None
    /// while there are none, or while a window is over all of them.
    pub fn heads(&self, area: Rect) -> Vec<Pane> {
        if self.head <= 0 || self.full.is_some() || matches!(self.layout, Layout::Leaf(_)) {
            return Vec::new();
        }
        let tiles = self.tiles(&self.layout, area).into_iter();
        tiles.map(|p| Pane { rect: Rect::new(p.rect.x, p.rect.y, p.rect.w, self.head_of(p.rect.h)), ..p }).collect()
    }

    /// The window whose head is under a point.
    pub fn head_at(&self, area: Rect, x: i32, y: i32) -> Option<Pane> {
        if self.head <= 0 || self.float_at(area, x, y).is_some() {
            return None;
        }
        self.heads(area).into_iter().find(|p| p.rect.contains(x, y))
    }

    /// The panes `layout` makes of `area`, which need not be how it is now.
    fn tiles(&self, layout: &Layout, area: Rect) -> Vec<Pane> {
        let mut out = Vec::new();
        collect_panes(layout, area, self.unit(), &mut out);
        out
    }

    /// The least a pane or a float is given: twenty-odd columns by three lines
    /// and a modeline.
    fn least(&self) -> (i32, i32) {
        (self.title_h * 8, self.title_h * 4)
    }

    fn unit(&self) -> Unit {
        Unit { least: self.least(), seam: self.seam }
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
            collect_dividers(&self.layout, area, self.unit(), &mut Vec::new(), &mut out);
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
        // A hairline takes a margin to hit, and most of a gap is one already.
        let m = ((self.title_h / 6).max(DIVIDER) - self.seam / 2).max(2);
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
        // Of what the two sides share, as `halves` has it.
        let (at, of) = match divider.dir {
            Split::Columns => (x - area.x, area.w - self.seam),
            Split::Rows => (y - area.y, area.h - self.seam),
        };
        if of <= 0 {
            return;
        }
        let ratio = at as f32 / of as f32;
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

/// The least `node` can be drawn in with `unit` for every pane.
fn least_of(node: &Layout, unit: Unit) -> (i32, i32) {
    let Layout::Split { dir, first, second, .. } = node else { return unit.least };
    let (a, b) = (least_of(first, unit), least_of(second, unit));
    match dir {
        Split::Columns => (a.0 + unit.seam + b.0, a.1.max(b.1)),
        Split::Rows => (a.0.max(b.0), a.1 + unit.seam + b.1),
    }
}

/// Split `area` into the two child rectangles, leaving the seam between.
/// `ratio` is a wish: neither side gets less than its panes need at `unit` each,
/// and where there is not room for both they share in proportion to that.
fn halves(area: Rect, dir: Split, ratio: f32, sides: [&Layout; 2], unit: Unit) -> (Rect, Rect, Rect) {
    let seam = unit.seam;
    let along = |(w, h): (i32, i32)| if dir == Split::Columns { w } else { h };
    let usable = (along((area.w, area.h)) - seam).max(0);
    let [lo, hi] = sides.map(|n| along(least_of(n, unit)));
    let a = match lo + hi <= usable {
        true => {
            let ratio = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
            ((usable as f32 * ratio).round() as i32).clamp(lo, usable - hi)
        }
        false => (usable as f32 * lo as f32 / (lo + hi) as f32).round() as i32,
    };
    match dir {
        Split::Columns => (
            Rect::new(area.x, area.y, a, area.h),
            Rect::new(area.x + a + seam, area.y, usable - a, area.h),
            Rect::new(area.x + a, area.y, seam, area.h),
        ),
        Split::Rows => (
            Rect::new(area.x, area.y, area.w, a),
            Rect::new(area.x, area.y + a + seam, area.w, usable - a),
            Rect::new(area.x, area.y + a, area.w, seam),
        ),
    }
}

fn collect_panes(node: &Layout, area: Rect, unit: Unit, out: &mut Vec<Pane>) {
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
            let (a, b, _) = halves(area, *dir, *ratio, [first, second], unit);
            collect_panes(first, a, unit, out);
            collect_panes(second, b, unit, out);
        }
    }
}

fn collect_dividers(node: &Layout, area: Rect, unit: Unit, path: &mut Vec<Side>, out: &mut Vec<Divider>) {
    let Layout::Split {
        dir,
        ratio,
        first,
        second,
    } = node
    else {
        return;
    };
    let (a, b, bar) = halves(area, *dir, *ratio, [first, second], unit);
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

    /// With one modeline for the frame each of several panes has its name over it, and
    /// what is measured and clicked as the pane is what is under that.
    #[test]
    fn a_head_is_over_every_pane_of_several_and_over_no_only_one() {
        let area = Rect::new(0, 30, 800, 600);
        let mut f = Frame::new(1);
        f.head = 20;
        assert!(f.heads(area).is_empty());
        assert_eq!(f.panes(area)[0].rect, area);
        f.split(Split::Columns);
        let (heads, panes) = (f.heads(area), f.panes(area));
        assert_eq!(heads.len(), 2);
        for (h, p) in heads.iter().zip(&panes) {
            assert_eq!((h.window, h.rect.x, h.rect.w), (p.window, p.rect.x, p.rect.w));
            assert_eq!((h.rect.y, h.rect.h), (30, 20));
            assert_eq!((p.rect.y, p.rect.h), (50, 580));
            assert_eq!(f.head_at(area, h.rect.x + 4, 35).map(|p| p.window), Some(p.window));
            assert_eq!(f.window_at(area, h.rect.x + 4, 35), None);
        }
        assert!(f.head_at(area, 4, 60).is_none());
        // Nothing of it is left once one window is over them all, and none by default.
        f.full = Some(panes[0].window);
        assert!(f.heads(area).is_empty());
        (f.full, f.head) = (None, 0);
        assert!(f.heads(area).is_empty());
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

    /// The renderer's half of the bargain: whatever it says goes between two panes
    /// is what every question about where they are is answered with.
    #[test]
    fn panes_a_gap_apart_tile_the_frame_and_their_divider_is_the_gap() {
        let mut f = Frame::new(0);
        f.split(Split::Columns);
        f.split(Split::Rows);
        for seam in [1, 24] {
            f.seam = seam;
            let r: Vec<Rect> = f.panes(AREA).iter().map(|p| p.rect).collect();
            assert_eq!(r[0].w + seam + r[1].w, AREA.w);
            assert_eq!(r[1].h + seam + r[2].h, AREA.h);
            let d = f.dividers(AREA);
            assert_eq!((d[0].rect.w, d[1].rect.h), (seam, seam));
            // Taken hold of anywhere in it, and a hairline from a little beside it.
            for x in [d[0].rect.x - 1, d[0].rect.x, d[0].rect.x + seam] {
                assert_eq!(f.divider_at(AREA, x, 500).map(|d| d.path), Some(vec![]), "{seam} {x}");
            }
            let to = d[0].rect.x - 90;
            f.drag_divider(&d[0], to, 0);
            assert!((f.panes(AREA)[0].rect.w - to).abs() <= 1);
        }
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

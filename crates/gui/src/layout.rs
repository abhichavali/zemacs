//! Where every node ends up, and which one a click landed on.
//!
//! One walk down the tree to ask each node how big it wants to be, and one back
//! up placing it, as a flexbox does: `Auto` is answered by the walk down, what is
//! left over by the walk back up, and the two never have to iterate to a fixed
//! point. A size asked for twice is remembered ([`Ctx::sizes`]), so a tree costs
//! its nodes and not its nodes times its depth.
//!
//! Nothing here is incremental. A page is laid out whole when it changes, and
//! *not* when it scrolls, or when something in it is pointed at or chosen: frames
//! are placed as though nothing had scrolled, and whoever paints or asks what is
//! under a point adds how far it has ([`Layout::offset`]).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use crate::wrap::{align_lines, clamp_u32, excerpt, line_width, longest_word, wrap_to, Line};
use crate::{Align, Block, Dir, Justify, Length, List, Measure, Node, NodeId, Rect, Run, Scene, Style, Tag};

/// How deep the tree may nest before layout gives up on it.
///
/// ponytail: a depth cap rather than a cycle check. Node ids are integers Lisp
/// computed, so a block can name a block that names it back — `push` cannot
/// prevent it, since the second node is pushed after the first already listed
/// it. A cap costs one comparison per node and turns "the editor hangs" into "a
/// pathological scene is truncated". Ceiling: a document genuinely nested 64
/// deep, which no prose is. The upgrade path is marking nodes as they are
/// entered and refusing a repeat, which costs a bitset the size of the arena.
pub(crate) const MAX_DEPTH: u32 = 64;

/// What a paragraph that is to fit is set at instead, in percent, when its longest
/// word is wider than the page: the first of these that it fits at, or the last.
pub const FITS: [u16; 3] = [84, 70, 58];

/// As much room as a cell of a table could want.
const WIDE: i32 = i32::MAX / 8;

/// Every node's place on the page, flat and in paint order.
///
/// Flat because painting wants one loop and hit testing wants the same loop
/// backwards, and a tree would make one of them recursive for no gain. Parents
/// come before their children and siblings come in order, so the *last* frame
/// containing a point is the innermost thing under it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub frames: Vec<Frame>,
    /// What scrolls, by number: the blocks that say so, or the page itself when
    /// none does. [`Scene::scroll`] is how far the first has.
    pub regions: Vec<Region>,
    /// Whether that is the page itself. It is then cut off where the window is, and
    /// not where the margins it was laid out inside begin.
    pub page: bool,
}

/// Something that scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// What can be seen of it, in the coordinates of the region it is in.
    pub view: Rect,
    pub parent: Option<usize>,
    /// How tall what is in it is.
    pub height: i32,
    /// It stays at its end: [`Block::stick`].
    pub stick: bool,
}

/// One node, placed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub node: NodeId,
    /// In the viewport's own coordinates, before anything has scrolled.
    pub rect: Rect,
    /// The nearest [`Tag`] enclosing this node, resolved on the way down.
    pub tag: Option<Tag>,
    /// The region it scrolls with, if it does.
    pub region: Option<usize>,
    /// The lines a [`Node::Text`] broke into. Empty for every other kind.
    pub lines: Vec<Line>,
    /// The runs those are of, where they are not the node's own word for word: a
    /// cell's text, or what is typed.
    pub runs: Option<Vec<Run>>,
    /// How tall one row of a [`Node::List`] is. 0 for every other kind.
    pub row: i32,
    /// The place in [`Layout::frames`] after the last one that is inside this one: a
    /// block that is faint or turned is so with all of them.
    pub end: usize,
}

/// What is under a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub node: NodeId,
    /// The nearest tag enclosing it.
    pub tag: Option<Tag>,
    /// Which of the rows shown, for a list.
    pub row: Option<usize>,
}

impl Layout {
    /// Where a node ended up, for the commands that mean "go there".
    ///
    /// ponytail: a scan of the frame list rather than an index beside it. The
    /// list is a document's worth of boxes and this is called on a keystroke
    /// that jumps, not on the frame loop. Ceiling: a mode that asks per frame,
    /// which would want a `Vec<usize>` from node id to frame built once here.
    pub fn rect_of(&self, node: NodeId) -> Option<Rect> {
        self.frames.iter().find(|f| f.node == node).map(|f| f.rect)
    }

    /// How tall the thing that scrolls is.
    pub fn content_height(&self) -> i32 {
        self.regions.first().map_or(0, |r| r.height)
    }

    /// How far region `n` can be scrolled.
    pub fn furthest(&self, n: usize) -> i32 {
        self.regions.get(n).map_or(0, |r| (r.height - r.view.h).max(0))
    }

    /// How far region `n` of `scene` is scrolled, of what there is of it. One that stays
    /// at its end is there for as long as nobody has moved it since it last was, however
    /// much has arrived under it.
    pub fn scrolled(&self, scene: &Scene, n: usize) -> i32 {
        let (at, most) = (scene.scrolled(n), self.furthest(n));
        match self.regions.get(n).is_some_and(|r| r.stick) && scene.rested(n) == at {
            true => most,
            false => at.clamp(0, most),
        }
    }

    /// Where the page has the buffer's own text, if it does, and where that is now.
    pub fn area(&self, scene: &Scene) -> Option<Rect> {
        let id = scene.area()?;
        let f = self.frames.iter().find(|f| f.node == id)?;
        Some(Rect { y: f.rect.y - self.offset(f.region, &|n| self.scrolled(scene, n)), ..f.rect })
    }

    /// The named parts of the page, each with the region it scrolls with and its place.
    fn names<'s>(&'s self, scene: &'s Scene) -> impl Iterator<Item = (&'s Arc<str>, Option<usize>, Rect)> + 's {
        self.frames.iter().filter_map(|f| match scene.node(f.node)? {
            Node::Block(Block { name: Some(name), .. }) => Some((name, f.region, f.rect)),
            _ => None,
        })
    }

    /// How far the region of the part called `name` has to have scrolled for that part
    /// to be at the top of it, `air` from the edge. In a region beside the one the keys
    /// scroll, a list of contents, it is only as far as brings it into sight.
    pub fn bring(&self, scene: &Scene, name: &str, air: i32) -> Option<(usize, i32)> {
        let (_, region, rect) = self.names(scene).find(|(n, ..)| ***n == *name)?;
        let n = region?;
        let view = self.regions.get(n)?.view;
        let top = rect.y - air - view.y;
        let to = match n {
            0 => top,
            n => self.scrolled(scene, n).max(rect.y + rect.h + air - view.y - view.h).min(top),
        };
        Some((n, to.clamp(0, self.furthest(n))))
    }

    /// The named part that is being read: the last to have begun in the upper third of
    /// what is seen of the page, or the last of all once the page is at its end.
    pub fn reading<'s>(&'s self, scene: &'s Scene) -> Option<&'s Arc<str>> {
        let (view, at) = (self.regions.first()?.view, self.scrolled(scene, 0));
        let line = if at > 0 && at == self.furthest(0) { view.h } else { view.h / 3 };
        let mut out = None;
        for (name, _, rect) in self.names(scene).filter(|(_, region, _)| *region == Some(0)) {
            if out.is_none() || rect.y - at - view.y <= line {
                out = Some(name);
            }
        }
        out
    }

    /// How far up something in `region` is drawn from where it was placed, each
    /// region having been scrolled by what `scrolled` says.
    pub fn offset(&self, region: Option<usize>, scrolled: &dyn Fn(usize) -> i32) -> i32 {
        let (mut sum, mut at) = (0, region);
        // A region's parent has a smaller number, so this ends.
        while let Some(n) = at {
            sum += scrolled(n);
            at = self.regions.get(n).and_then(|r| r.parent);
        }
        sum
    }

    /// The part of the viewport that shows any of `region`, on screen.
    pub fn view(&self, region: Option<usize>, viewport: Rect, scrolled: &dyn Fn(usize) -> i32) -> Rect {
        if self.page {
            return viewport;
        }
        let (mut out, mut at) = (viewport, region);
        while let Some(r) = at.and_then(|n| self.regions.get(n)) {
            let y = r.view.y - self.offset(r.parent, scrolled);
            out = out.within(Rect { y, ..r.view });
            at = r.parent;
        }
        out
    }

    /// The region under a point, which is what the wheel turns.
    pub fn region_at(&self, scene: &Scene, x: i32, y: i32) -> usize {
        let scrolled = |n| self.scrolled(scene, n);
        let inside = |n: &usize| {
            let r = self.regions[*n];
            Rect { y: r.view.y - self.offset(r.parent, &scrolled), ..r.view }.contains(x, y)
        };
        (0..self.regions.len()).rev().find(inside).unwrap_or(0)
    }

    /// Where the item the keyboard is on is, and the region it is in.
    pub fn selected(&self, scene: &Scene) -> Option<(Option<usize>, Rect)> {
        let (node, row) = scene.item(scene.selected?)?;
        let f = self.frames.iter().find(|f| f.node == node)?;
        let rect = match f.row {
            0 => f.rect,
            h => Rect { y: f.rect.y + row as i32 * h, h, ..f.rect },
        };
        Some((f.region, rect))
    }

    /// How far the region of the chosen item has to have scrolled for all of it to
    /// be seen, with `air` to spare. The first item brings what is above it into
    /// view as well, since nothing else would.
    pub fn reveal(&self, scene: &Scene, air: i32) -> Option<(usize, i32)> {
        let (region, rect) = self.selected(scene)?;
        let n = region?;
        let view = self.regions.get(n)?.view;
        let least = rect.y + rect.h + air - (view.y + view.h);
        let most = if scene.selected == Some(0) { 0 } else { rect.y - air - view.y };
        Some((n, self.scrolled(scene, n).max(least).min(most).clamp(0, self.furthest(n))))
    }
}

/// Place every node of `scene` inside `viewport`, measuring text with `m`.
///
/// The root is laid out as though the viewport were its parent's content box:
/// `Fill` and `Pct(100)` make it exactly as wide as the pane, and `Auto` makes
/// it as tall as its contents — which is what leaves something for
/// [`Scene::scroll`] to move.
///
/// An empty scene, a viewport of no width and a paragraph of no text all lay
/// out to nothing. None of them is an error: they are what a document looks
/// like a moment before it is finished, and a layout engine that panicked on
/// them would take the editor with it.
pub fn layout(scene: &Scene, viewport: Rect, m: &dyn Measure) -> Layout {
    let Some(root) = scene.root() else {
        return Layout::default();
    };
    let ctx = Ctx::new(scene, m, None);
    let own = scene.nodes.iter().any(|n| matches!(n, Node::Block(b) if b.scroll));
    let (w, h) = ctx.measure(root, viewport.w, viewport.h, 0);
    let mut out = Layout { page: !own, ..Layout::default() };
    if !own {
        out.regions.push(Region { view: viewport, parent: None, height: h, stick: false });
    }
    let rect = Rect { x: viewport.x, y: viewport.y, w, h };
    ctx.place(root, rect, None, (!own).then_some(0), 0, &mut out);
    if !own {
        // The lowest box and not only the root's, which one of a stated height can
        // be shorter than.
        let bottom = out.frames.iter().map(|f| f.rect.y + f.rect.h).max().unwrap_or(viewport.y);
        out.regions[0].height = bottom - viewport.y;
    }
    out
}

/// One row of a list, `w` wide and with its corner at nothing: number `row` of the
/// table. Asked for as rows come into view, so that a list costs what is seen of it.
pub fn row(scene: &Scene, list: &List, row: u32, w: i32, h: i32, m: &dyn Measure) -> Layout {
    let ctx = Ctx::new(scene, m, Some((list, row as usize)));
    let mut out = Layout::default();
    ctx.place(list.template, Rect { x: 0, y: 0, w, h }, None, None, 0, &mut out);
    out
}

/// What is under `(x, y)`, with the page scrolled as `scene` says and seen in `window`,
/// which is what [`Layout::view`] is given to paint it.
///
/// Innermost wins, because paint order puts a child after its parent and this
/// walks backwards. Inside a paragraph it goes further still and resolves to
/// the *run*: a tagged word outranks the block around it, which is the whole
/// reason a run may carry a tag, and a link that reported the paragraph's tag
/// would be no link at all.
///
/// The node id comes back even when there is no tag, so a mode can tell "you
/// clicked the figure, which means nothing" from "you clicked outside the
/// scene".
pub fn hit(layout: &Layout, scene: &Scene, window: Rect, x: i32, y: i32) -> Option<Hit> {
    let scrolled = |n| layout.scrolled(scene, n);
    // Asked once for a stretch of frames that scroll together, and not for each.
    let mut last: Option<(Option<usize>, i32, bool)> = None;
    for f in layout.frames.iter().rev() {
        let (region, off, seen) = match last {
            Some(l @ (region, ..)) if region == f.region => l,
            _ => {
                let seen = layout.view(f.region, window, &scrolled).contains(x, y);
                (f.region, layout.offset(f.region, &scrolled), seen)
            }
        };
        last = Some((region, off, seen));
        let y = y + off;
        if !seen || !f.rect.contains(x, y) {
            continue;
        }
        if f.row > 0 {
            let row = ((y - f.rect.y) / f.row) as usize;
            return Some(Hit { node: f.node, tag: f.tag, row: Some(row) });
        }
        for l in &f.lines {
            let top = f.rect.y + l.y;
            if y < top || y >= top + l.height {
                continue;
            }
            for p in &l.pieces {
                let left = f.rect.x + p.x;
                if p.tag.is_some() && x >= left && x < left + p.width {
                    return Some(Hit { node: f.node, tag: p.tag, row: None });
                }
            }
        }
        return Some(Hit { node: f.node, tag: f.tag, row: None });
    }
    None
}

/// The length a node declares along one axis, if it declares one at all.
///
/// A paragraph and a figure are always exactly their own size, so both answer
/// `Auto`: there is no length on them to state it with, and none they could
/// honour if there were.
fn declared(node: &Node, axis: Dir) -> Length {
    match (node, axis) {
        (Node::Block(b), Dir::Row) => b.width,
        (Node::Block(b), Dir::Column) => b.height,
        (Node::Rect { w, .. }, Dir::Row) => *w,
        (Node::Rect { h, .. }, Dir::Column) => *h,
        (Node::Canvas { w, .. }, Dir::Row) => *w,
        (Node::Canvas { h, .. }, Dir::Column) => *h,
        // As wide as there is room for, and as tall as its rows.
        (Node::List(_) | Node::TextArea { .. }, Dir::Row) => Length::Fill,
        _ => Length::Auto,
    }
}

/// `(main, cross)` for a block stacking in `dir`, out of a `(width, height)`. And
/// back again, being its own inverse.
fn along(dir: Dir, w: i32, h: i32) -> (i32, i32) {
    match dir {
        Dir::Column => (h, w),
        Dir::Row => (w, h),
    }
}

/// Share `room` among the columns of a table that want so much each, and have a word so
/// long. What a short column wants it gets, since a key's name broken over two lines is
/// what makes a table unreadable, and the long ones have the rest in proportion.
pub(crate) fn column_widths(want: &[i32], least: &[i32], room: i32) -> Vec<i32> {
    let mut out = want.to_vec();
    if want.iter().map(|&w| i64::from(w)).sum::<i64>() <= i64::from(room) {
        return out;
    }
    let (mut left, mut open) = (room, (0..want.len()).collect::<Vec<_>>());
    while let Some(at) = open.iter().position(|&c| want[c] <= left / open.len() as i32) {
        left -= want[open.remove(at)];
    }
    // No narrower than its longest word, as far as an even share goes.
    let even = |left: i32, n: usize| left / (n as i32).max(1);
    loop {
        let total: i64 = open.iter().map(|&c| i64::from(want[c])).sum::<i64>().max(1);
        let part = |c: usize| (i64::from(left) * i64::from(want[c]) / total) as i32;
        let held = |c: usize| least[c].min(even(left, open.len()));
        match open.iter().position(|&c| open.len() > 1 && part(c) < held(c)) {
            Some(at) => {
                let c = open[at];
                out[c] = held(c);
                left -= out[c];
                open.remove(at);
            }
            None => {
                open.iter().for_each(|&c| out[c] = part(c));
                return out;
            }
        }
    }
}

/// What one child gets: its extent along the stacking axis and across it.
struct Share {
    node: NodeId,
    main: i32,
    cross: i32,
    /// What it had before the room left over was shared out, which is all that
    /// counts towards the size of an `Auto` parent.
    base: i32,
    /// What it takes of that room, and whether it gives way when there is none.
    grow: i32,
    shrink: bool,
    min: i32,
    max: i32,
}

/// One line of a block's children. All of them, unless the block wraps.
struct Shares {
    kids: Vec<Share>,
    cross: i32,
}

/// What does not change over one layout.
struct Ctx<'a> {
    scene: &'a Scene,
    m: &'a dyn Measure,
    /// The row a list's template is being laid out as.
    row: Option<(&'a List, usize)>,
    /// What [`Ctx::measure`] has answered. The two walks ask for a node's size
    /// once for each box around it, and every block asks about all it contains.
    sizes: RefCell<HashMap<(NodeId, i32, i32), (i32, i32)>>,
    /// How wide the columns of a row of a table are, by where the row is kept and the
    /// room inside it. All the rows of a table have the same ones.
    columns: RefCell<HashMap<(*const Block, i32), Rc<[i32]>>>,
}

impl<'a> Ctx<'a> {
    fn new(scene: &'a Scene, m: &'a dyn Measure, row: Option<(&'a List, usize)>) -> Self {
        Ctx { scene, m, row, sizes: RefCell::default(), columns: RefCell::default() }
    }

    /// A length of the page's in pixels, and one of padding.
    fn px(&self, n: i32) -> i32 {
        if self.scene.app() { self.m.pt(n) } else { n }
    }

    fn air(&self, n: i32) -> i32 {
        if self.scene.app() { self.m.air(n) } else { n }
    }

    /// Top, right, bottom and left.
    fn pad(&self, b: &Block) -> (i32, i32, i32, i32) {
        let p = b.pad;
        (self.air(p.top), self.air(p.right), self.air(p.bottom), self.air(p.left))
    }

    /// A [`Length`] in pixels, or `None` for `Auto` — which only the caller can
    /// answer, because "as big as the content" means something different to a rect
    /// with no children than it does to a block with several.
    fn fixed(&self, len: Length, avail: i32) -> Option<i32> {
        let avail = avail.max(0);
        match len {
            Length::Px(p) => Some(self.px(p).max(0)),
            // Integer arithmetic throughout, so three thirds of a hundred leave a
            // pixel over. A percentage is for a measure of prose, not for a seam.
            Length::Pct(p) => Some((avail as i64 * p as i64 / 100) as i32),
            Length::Fill => Some(avail),
            Length::Auto => None,
        }
    }

    /// What `b` holds its size between.
    fn bounds(&self, b: &Block) -> ((i32, i32), (i32, i32)) {
        let most = |n: i32| if n > 0 { self.px(n) } else { i32::MAX };
        ((self.px(b.min.0), most(b.max.0)), (self.px(b.min.1), most(b.max.1)))
    }

    /// How tall one row of a list is: a line of the editor's own words, and its air.
    fn row_h(&self, list: &List) -> i32 {
        let label = Style { family: crate::Family::Ui, chrome: true, ..Style::default() };
        (self.m.line(label).0 + self.air(list.height)).max(1)
    }

    /// The runs of a paragraph as they are drawn, if that is not as they are.
    fn resolve(&self, runs: &[Run]) -> Option<Vec<Run>> {
        let live = |r: &Run| matches!(r, Run::Cell { .. } | Run::Field { .. } | Run::Tally { .. });
        if !runs.iter().any(live) {
            return None;
        }
        let words = |text: &str, style: Style| Run::Text { text: text.to_string(), style, tag: None };
        let mut out = Vec::with_capacity(runs.len());
        for r in runs {
            out.push(match r {
                Run::Cell { col, style, when, around } => {
                    let text = self.row.map_or("", |(l, row)| l.rows.cell(row, usize::from(*col)));
                    match (when.iter().find(|(value, _)| value == text), around) {
                        (Some((_, run)), _) => run.clone(),
                        (None, Some(mark)) => {
                            excerpt(text, self.scene.field().map_or("", |f| &f.text), *style, *mark, &mut out);
                            continue;
                        }
                        (None, None) => words(text, *style),
                    }
                }
                Run::Field { style } => match self.scene.field() {
                    Some(f) if f.text.is_empty() => {
                        words(&f.placeholder, Style { face: Some(crate::ink::TERTIARY), ..*style })
                    }
                    Some(f) => words(&f.text, *style),
                    None => words("", *style),
                },
                Run::Tally { style } => words(&self.scene.tally().to_string(), *style),
                r => r.clone(),
            });
        }
        Some(out)
    }

    /// The runs of a paragraph as they are drawn in a box so wide, if that is not as
    /// they are.
    fn said(&self, runs: &[Run], fit: bool, avail_w: i32) -> Option<Vec<Run>> {
        let live = self.resolve(runs);
        let now = live.as_deref().unwrap_or(runs);
        if !fit || longest_word(now, self.m) <= avail_w {
            return live;
        }
        let at = |pct: u16| -> Vec<Run> { now.iter().map(|r| r.smaller(pct)).collect() };
        let [tries @ .., last] = &FITS;
        Some(tries.iter().map(|&p| at(p)).find(|r| longest_word(r, self.m) <= avail_w).unwrap_or_else(|| at(*last)))
    }

    /// How narrow a cell of a table can be before a word in it is broken.
    fn least(&self, id: NodeId, depth: u32) -> i32 {
        let (Some(node), true) = (self.scene.node(id), depth <= MAX_DEPTH) else {
            return 0;
        };
        match node {
            Node::Text { runs, .. } => longest_word(self.resolve(runs).as_deref().unwrap_or(runs), self.m),
            Node::Image { width, .. } => clamp_u32(*width),
            Node::Rect { w, .. } | Node::Canvas { w, .. } => self.fixed(*w, 0).unwrap_or(0),
            Node::List(_) | Node::TextArea { .. } => 0,
            Node::Block(b) => {
                let (_, right, _, left) = self.pad(b);
                let kids = b.children.iter().map(|&c| self.least(c, depth + 1));
                let inside: i32 = match b.dir {
                    Dir::Row if !b.wrap => kids.sum::<i32>() + self.air(b.gap) * (b.children.len() as i32 - 1).max(0),
                    _ => kids.max().unwrap_or(0),
                };
                (inside + left + right).max(self.bounds(b).0 .0)
            }
        }
    }

    /// Settle how wide the columns of the table `b` are, for its rows to find in
    /// [`Ctx::shares`].
    fn set_columns(&self, b: &'a Block, inner_w: i32, depth: u32) {
        let inside = |c| match self.scene.node(c) {
            Some(Node::Block(r)) if r.dir == Dir::Row => {
                let (_, right, _, left) = self.pad(r);
                Some((r, (inner_w - left - right).max(0)))
            }
            _ => None,
        };
        let rows: Vec<(&Block, i32)> = self.flow(b, inner_w).filter_map(inside).collect();
        let Some(&(first, room)) = rows.first() else { return };
        if self.columns.borrow().contains_key(&(first as *const Block, room)) {
            return;
        }
        let (mut want, mut least) = (Vec::new(), Vec::new());
        for &(r, w) in &rows {
            for (n, c) in self.flow(r, w).enumerate() {
                want.resize(want.len().max(n + 1), 0);
                least.resize(want.len(), 0);
                want[n] = self.measure(c, WIDE, 0, depth + 2).0.max(want[n]);
                least[n] = self.least(c, depth + 2).max(least[n]);
            }
        }
        let gaps = self.air(first.gap) * (want.len() as i32 - 1).max(0);
        let widths: Rc<[i32]> = column_widths(&want, &least, (room - gaps).max(0)).into();
        for (r, w) in rows {
            self.columns.borrow_mut().insert((r as *const Block, w), widths.clone());
        }
    }

    /// The size `id` settles on when offered a box of `avail_w` by `avail_h`.
    ///
    /// This is the walk down. It answers `Auto` — and only `Auto` needs answering,
    /// since every other case is arithmetic on the box that was offered.
    fn measure(&self, id: NodeId, avail_w: i32, avail_h: i32, depth: u32) -> (i32, i32) {
        let (Some(node), true) = (self.scene.node(id), depth <= MAX_DEPTH) else {
            return (0, 0);
        };
        match node {
            // A figure is its own size and there is nothing to negotiate; `depth`
            // is inert at block level, having no baseline to hang from. The clamp
            // is not paranoia about a real bitmap, it is that the width arrived
            // from Lisp and `as i32` on four billion would come out negative, which
            // would then be quietly subtracted from a parent.
            Node::Image { width, height, .. } => (clamp_u32(*width), clamp_u32(*height)),
            Node::Rect { w, h, .. } => {
                (self.fixed(*w, avail_w).unwrap_or(0), self.fixed(*h, avail_h).unwrap_or(0))
            }
            // One side of a drawing that says how many units it is each way is as long
            // as the other makes it.
            Node::Canvas { w, h, canvas } => {
                let part = canvas.units.map_or(0.0, |[w, h]| if w.0 > 0.0 && h.0 > 0.0 { h.0 / w.0 } else { 0.0 });
                let of = |n: i32, k: f32| (n as f32 * k).round() as i32;
                match (self.fixed(*w, avail_w), self.fixed(*h, avail_h)) {
                    (Some(w), None) => (w, of(w, part)),
                    (None, Some(h)) if part > 0.0 => (of(h, 1.0 / part), h),
                    (w, h) => (w.unwrap_or(0), h.unwrap_or(0)),
                }
            }
            Node::List(l) => (avail_w.max(0), self.row_h(l) * l.shown.len() as i32),
            Node::TextArea { least, .. } => (avail_w.max(0), self.m.area(*least)),
            Node::Text { .. } | Node::Block(_) => {
                let key = (id, avail_w, avail_h);
                if let Some(size) = self.sizes.borrow().get(&key) {
                    return *size;
                }
                let size = match node {
                    Node::Block(b) => self.block(b, avail_w, avail_h, depth),
                    // The *longest line*, not the width it was offered — that is
                    // what makes an `Auto` parent shrink to its prose rather than
                    // to its pane. The paragraph is then handed the parent's full
                    // measure to align inside; see `children`.
                    Node::Text { runs, lines, leading, fit, .. } => {
                        let live = self.said(runs, *fit, avail_w);
                        let lines = wrap_to(live.as_deref().unwrap_or(runs), avail_w, *lines, *leading, self.m);
                        let w = lines.iter().map(line_width).max().unwrap_or(0);
                        (w, lines.iter().map(|l| l.height).sum())
                    }
                    _ => (0, 0),
                };
                self.sizes.borrow_mut().insert(key, size);
                size
            }
        }
    }

    /// [`Ctx::measure`] for a block.
    ///
    /// Its own width is settled *before* the children are measured, so a paragraph
    /// inside a 200-pixel column wraps at 200 rather than at whatever the pane
    /// happened to be — which is the difference between a height that is right and
    /// one that is a guess nothing corrects later.
    ///
    /// ponytail: a percentage-sized child inside an `Auto` parent is measured
    /// against two different boxes — once against the box the parent was offered,
    /// which is what the parent sizes itself from, and once against the parent's
    /// own final width, which is what it actually gets. The same slack appears when
    /// a paragraph shares an `Auto` parent with a wider sibling. Both leave a box
    /// roomier than its contents, never contents outside their box. The upgrade
    /// path is the min-content/max-content pair CSS resolves this with.
    fn block(&self, b: &Block, avail_w: i32, avail_h: i32, depth: u32) -> (i32, i32) {
        let ((min_w, max_w), (min_h, max_h)) = self.bounds(b);
        let hold = |n: i32, min: i32, max: i32| n.min(max).max(min).max(0);
        let own_w = self.fixed(b.width, avail_w).map(|w| hold(w, min_w, max_w));
        let own_h = self.fixed(b.height, avail_h).map(|h| hold(h, min_h, max_h));
        if let (Some(w), Some(h)) = (own_w, own_h) {
            return (w, h);
        }
        let (top, right, bottom, left) = self.pad(b);
        let inner_w = (own_w.unwrap_or(hold(avail_w, min_w, max_w)) - left - right).max(0);
        let inner_h = (own_h.unwrap_or(hold(avail_h, min_h, max_h)) - top - bottom).max(0);
        let gap = self.air(b.gap);
        let between = |n: usize| gap * (n as i32 - 1).max(0);
        if b.table {
            self.set_columns(b, inner_w, depth);
        }
        let lines = self.shares(b, inner_w, inner_h, depth);
        // A child that lives on what is left over counts only for what it has
        // without it: anything more would make an `Auto` parent grow to make room
        // for a child that only wanted the room the parent already had. One that has
        // given way counts for what it has left, or the parent would stay too wide.
        let long = |l: &Shares| l.kids.iter().map(|k| k.base.min(k.main)).sum::<i32>() + between(l.kids.len());
        let main = lines.iter().map(long).max().unwrap_or(0);
        let cross = lines.iter().map(|l| l.cross).sum::<i32>() + between(lines.len());
        let (cw, ch) = along(b.dir, main, cross);
        (
            own_w.unwrap_or_else(|| hold(cw + left + right, min_w, max_w)),
            own_h.unwrap_or_else(|| hold(ch + top + bottom, min_h, max_h)),
        )
    }

    /// The children of `b` in its flow, given the room across its inside: not those
    /// placed over it, nor those there is too much or too little room for.
    fn flow(&self, b: &'a Block, inner_w: i32) -> impl Iterator<Item = NodeId> + '_ {
        b.children.iter().copied().filter(move |&c| match self.scene.node(c) {
            Some(Node::Block(k)) => {
                k.place.is_none()
                    && (k.above == 0 || inner_w >= self.px(k.above))
                    && (k.below == 0 || inner_w < self.px(k.below))
                    && (!k.empty || self.scene.tally() == 0)
            }
            // A child naming a node that does not exist still takes its turn: it
            // has no size but keeps its gap, so that a dangling id, which is
            // arithmetic Lisp got wrong, does not renumber everything after it.
            _ => true,
        })
    }

    /// What each of a block's children gets in a content box of `inner_w` by `inner_h`.
    ///
    /// Asked on the way down, where it decides how large the block is, and on the way up,
    /// where it decides where they go, and it has to be one answer: the text of a list item
    /// fills what its bullet leaves of a row, and measured in *all* of the row it came out a
    /// line shorter than it was then drawn, over the item after it.
    ///
    /// ponytail: a child that grows is measured twice, for the size it has and for the one
    /// it gets, and so is each that grows inside of it: rows in rows cost twice as much a
    /// level. Nobody nests twenty; the way out is what CSS does, sizes that depend on no box.
    fn shares(&self, b: &Block, inner_w: i32, inner_h: i32, depth: u32) -> Vec<Shares> {
        let (room, _) = along(b.dir, inner_w, inner_h);
        let gap = self.air(b.gap);
        let ask = |c: NodeId, main: i32| {
            let (w, h) = match b.dir {
                Dir::Row => (main, inner_h),
                Dir::Column => (inner_w, main),
            };
            let (w, h) = self.measure(c, w, h, depth + 1);
            along(b.dir, w, h)
        };
        let mut lines: Vec<Shares> = Vec::new();
        let mut used = 0;
        // The row of a table has its columns given.
        let columns = self.columns.borrow().get(&(b as *const Block, inner_w)).cloned();
        if let Some(columns) = columns {
            let one = |(node, &main): (NodeId, &i32)| {
                let cross = ask(node, main).1;
                Share { node, main, cross, base: main, grow: 0, shrink: false, min: 0, max: main }
            };
            let kids: Vec<Share> = self.flow(b, inner_w).zip(columns.iter()).map(one).collect();
            let cross = kids.iter().map(|k| k.cross).max().unwrap_or(0);
            return vec![Shares { kids, cross }];
        }
        for node in self.flow(b, inner_w) {
            let kid = self.scene.node(node);
            let fill = kid.map(|n| declared(n, b.dir)) == Some(Length::Fill);
            let (mut min, mut max, mut grow, mut shrink) = (0, i32::MAX, i32::from(fill), false);
            match kid {
                Some(Node::Block(k)) => {
                    let (w, h) = self.bounds(k);
                    (min, max) = if b.dir == Dir::Row { w } else { h };
                    grow = grow.max(i32::from(k.grow));
                    shrink = k.shrink;
                }
                // A line that may be cut short is one that may be made shorter.
                Some(Node::Text { lines, .. }) => shrink = *lines > 0 && b.dir == Dir::Row,
                _ => {}
            }
            let (main, cross) = if fill { (min, 0) } else { ask(node, room) };
            let share = Share { node, main, cross, base: main, grow, shrink, min, max };
            let fits = !b.wrap || lines.is_empty() || used + gap + main <= room;
            match lines.last_mut().filter(|_| fits) {
                Some(line) => {
                    used += gap + main;
                    line.kids.push(share);
                }
                None => {
                    used = main;
                    lines.push(Shares { kids: vec![share], cross: 0 });
                }
            }
        }
        for line in &mut lines {
            let gaps = gap * (line.kids.len() as i32 - 1);
            self.share_out(&mut line.kids, room - gaps);
            for k in &mut line.kids {
                if k.main != k.base || k.grow > 0 {
                    k.cross = ask(k.node, k.main).1;
                }
                line.cross = line.cross.max(k.cross);
            }
        }
        lines
    }

    /// Share out what is left of `room` among the children that grow, or take what
    /// is missing from those that give way.
    fn share_out(&self, kids: &mut [Share], room: i32) {
        // One that reaches its limit leaves the rest to the others, so this goes
        // round again, once for each that does.
        for _ in 0..=kids.len() {
            let left = room - kids.iter().map(|k| k.main).sum::<i32>();
            let growing = left > 0;
            let open = |k: &Share| match growing {
                true => k.grow > 0 && k.main < k.max,
                false => k.shrink && k.main > k.min,
            };
            // What each takes is in proportion to its share, or to its size.
            let weight = |k: &Share| if growing { k.grow } else { k.main - k.min };
            let total: i64 = kids.iter().filter(|k| open(k)).map(|k| i64::from(weight(k))).sum();
            if left == 0 || total == 0 {
                return;
            }
            // The pixels that do not divide evenly go to the earliest, one each.
            // Dropping them instead would leave a seam at the end of the block that
            // is one pixel wide and perfectly visible.
            let part = |k: &Share| (i64::from(left) * i64::from(weight(k)) / total) as i32;
            let mut extra = left - kids.iter().filter(|k| open(k)).map(part).sum::<i32>();
            for k in kids.iter_mut().filter(|k| open(k)) {
                let more = part(k) + extra.signum();
                extra -= extra.signum();
                k.main = (k.main + more).clamp(k.min, k.max);
            }
        }
    }

    /// Emit a frame for `id` at `rect`, and for its children.
    ///
    /// This is the walk back up. Everything about the node's own box is decided by
    /// the time it is called — the parent worked it out — so all this does is
    /// record it, inherit the tag, and share out what is left over.
    fn place(&self, id: NodeId, rect: Rect, tag: Option<Tag>, region: Option<usize>, depth: u32, out: &mut Layout) {
        let (Some(node), true) = (self.scene.node(id), depth <= MAX_DEPTH) else {
            return;
        };
        let mut frame = Frame { node: id, rect, tag, region, lines: Vec::new(), runs: None, row: 0, end: 0 };
        let me = out.frames.len();
        match node {
            // Wrapped a second time, at the width the parent settled on rather than
            // the one it offered, and only now aligned — alignment needs the final
            // measure, which is the one thing the walk down did not have.
            Node::Text { runs, align, lines, leading, fit } => {
                frame.runs = self.said(runs, *fit, rect.w);
                frame.lines = wrap_to(frame.runs.as_deref().unwrap_or(runs), rect.w, *lines, *leading, self.m);
                align_lines(&mut frame.lines, rect.w, *align);
                out.frames.push(frame);
            }
            Node::Image { .. } | Node::Rect { .. } | Node::Canvas { .. } | Node::TextArea { .. } => out.frames.push(frame),
            Node::List(l) => {
                (frame.row, frame.tag) = (self.row_h(l), l.tag.or(tag));
                out.frames.push(frame);
            }
            Node::Block(b) => {
                // The block's own tag, if it has one, or the place it goes to, becomes
                // what everything inside inherits. `or` and not `and`: an untagged block passes its
                // parent's tag through, which is what makes "the nearest enclosing
                // tag" nearest rather than merely enclosing.
                let tag = b.tag.or(b.goes.is_some().then(|| crate::goes_tag(id))).or(tag);
                frame.tag = tag;
                out.frames.push(frame);
                let inside = if b.scroll {
                    out.regions.push(Region { view: rect, parent: region, height: 0, stick: b.stick });
                    Some(out.regions.len() - 1)
                } else {
                    region
                };
                let height = self.children(b, rect, tag, inside, depth, out);
                if let (true, Some(n)) = (b.scroll, inside) {
                    out.regions[n].height = height;
                }
            }
        }
        out.frames[me].end = out.frames.len();
    }

    /// Place the children of `b`, whose box is `rect`, and answer how tall a box
    /// that held them all would be.
    fn children(
        &self,
        b: &Block,
        rect: Rect,
        tag: Option<Tag>,
        region: Option<usize>,
        depth: u32,
        out: &mut Layout,
    ) -> i32 {
        let (top, right, bottom, left) = self.pad(b);
        let inner = Rect {
            x: rect.x + left,
            y: rect.y + top,
            w: (rect.w - left - right).max(0),
            h: (rect.h - top - bottom).max(0),
        };
        let gap = self.air(b.gap);
        let (room, across) = along(b.dir, inner.w, inner.h);
        if b.table {
            self.set_columns(b, inner.w, depth);
        }
        let lines = self.shares(b, inner.w, inner.h, depth);
        let mut line_at = 0;
        let mut end = 0;
        for line in &lines {
            // One line has the whole of the block across, however little is in it.
            let cross_room = if b.wrap && lines.len() > 1 { line.cross } else { across };
            let long = line.kids.iter().map(|k| k.main).sum::<i32>() + gap * (line.kids.len() as i32 - 1);
            let slack = (room - long).max(0);
            let (mut at, between) = match b.justify {
                Justify::Start => (0, 0),
                Justify::Center => (slack / 2, 0),
                Justify::End => (slack, 0),
                Justify::Between => (0, slack / (line.kids.len() as i32 - 1).max(1)),
            };
            for k in &line.kids {
                let node = self.scene.node(k.node);
                let auto = node.map(|n| declared(n, if b.dir == Dir::Row { Dir::Column } else { Dir::Row }));
                let cross = match node {
                    // A paragraph down a column is a block box: it takes the whole
                    // measure it was given and is ragged only on the right. That is
                    // what an `Align` on the paragraph aligns *within*, and it is
                    // deliberately not what the walk down reported — which is the
                    // longest line, so that an `Auto` parent still shrinks to the
                    // prose. Across a row a paragraph is a column of prose instead,
                    // and takes its own height.
                    //
                    // In an application's column that centres what is in it, one that
                    // says nothing of itself is a label, and centred like the rest.
                    Some(Node::Text { align, .. })
                        if b.dir == Dir::Column
                            && !(self.scene.app()
                                && *align == Align::Start
                                && matches!(b.align, Align::Center | Align::End)) =>
                    {
                        cross_room
                    }
                    Some(Node::Block(kid)) if b.align == Align::Stretch && auto == Some(Length::Auto) => {
                        let (w, h) = self.bounds(kid);
                        let (min, max) = if b.dir == Dir::Row { h } else { w };
                        cross_room.min(max).max(min)
                    }
                    _ => k.cross,
                };
                let slack = (cross_room - cross).max(0);
                let off = line_at
                    + match b.align {
                        Align::Start | Align::Stretch => 0,
                        Align::Center => slack / 2,
                        Align::End => slack,
                    };
                let r = match b.dir {
                    Dir::Column => Rect { x: inner.x + off, y: inner.y + at, w: cross, h: k.main },
                    Dir::Row if b.reverse => {
                        Rect { x: inner.x + inner.w - at - k.main, y: inner.y + off, w: k.main, h: cross }
                    }
                    Dir::Row => Rect { x: inner.x + at, y: inner.y + off, w: k.main, h: cross },
                };
                end = end.max(r.y + r.h - inner.y);
                self.place(k.node, r, tag, region, depth + 1, out);
                at += k.main + gap + between;
            }
            line_at += line.cross + gap;
        }
        for &c in &b.children {
            if let Some(Node::Block(k)) = self.scene.node(c) {
                if let Some(at) = k.place {
                    self.place(c, self.over(c, k, at, rect, depth), tag, region, depth + 1, out);
                }
            }
        }
        end + top + bottom
    }

    /// Where a child out of the flow goes: against the edges of `rect` it gives, and
    /// as large as it is unless two of them say otherwise.
    fn over(&self, id: NodeId, b: &Block, at: [Option<i32>; 4], rect: Rect, depth: u32) -> Rect {
        let [top, right, bottom, left] = at.map(|e| e.map(|n| self.px(n)));
        let room = |a: Option<i32>, z: Option<i32>, all: i32| (all - a.unwrap_or(0) - z.unwrap_or(0)).max(0);
        let (rw, rh) = (room(left, right, rect.w), room(top, bottom, rect.h));
        let (mut w, mut h) = self.measure(id, rw, rh, depth + 1);
        if left.is_some() && right.is_some() && b.width == Length::Auto {
            w = rw;
        }
        if top.is_some() && bottom.is_some() && b.height == Length::Auto {
            h = rh;
        }
        let start = |a: Option<i32>, z: Option<i32>, all: i32, own: i32| match (a, z) {
            (None, Some(z)) => all - z - own,
            (a, _) => a.unwrap_or(0),
        };
        Rect { x: rect.x + start(left, right, rect.w, w), y: rect.y + start(top, bottom, rect.h, h), w, h }
    }
}

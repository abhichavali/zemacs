//! A document laid out in pixels, for the things a grid of cells cannot say.
//!
//! Everything else the editor draws is cells, and `core::overlay` says so out
//! loud in its note on `Overlay::scale`: *the widest scale claimed by any
//! overlay touching a line sets that line's cell, and the grid stays a grid*.
//! That is the right trade for a buffer you are typing into — the cursor and
//! the renderer have to agree about where column 12 is — and it is a ceiling
//! nothing on the overlay side can lift. A heading is 1.5× only by making its
//! whole line 1.5×, a figure claims whole rows, and two columns are two columns
//! of monospace.
//!
//! A *scene* is the other thing a window can show. It is measured in pixels
//! rather than counted in cells, its text is wrapped by the font rather than by
//! arithmetic, and it is a tree rather than a sequence of lines. It is not an
//! editing surface and does not pretend to be one: a buffer showing a scene is
//! read-only, which is what `org-frozen` already enforces in core.
//!
//! # This crate cannot see a font, a window, or an editor
//!
//! It has no dependencies but the model of a drawing, which has none. Text is measured through [`Measure`], which
//! the renderer implements over the `Face` cache it already owns and the tests
//! implement as "every character is eight pixels wide" — so the whole engine
//! runs, and fails loudly, with nothing open. Depending on `zemacs-core` would
//! additionally be a cycle, since core is what holds a [`Scene`] — on the
//! `Buffer` showing it, so that killing the buffer takes the scene with it.
//!
//! # The shape of the thing
//!
//! A [`Scene`] is an arena of [`Node`]s and a root. A node is one of five
//! things: everything a page needs is these composed, and the widgets a page is
//! made of (a button, a tab, a card) are Lisp's, in `runtime/gui.lisp`. Two
//! earned their places by not being composable: a [`List`], which is ten thousand rows
//! of which forty are looked at, and a drawing, for all that a box of boxes cannot say.
//!
//! [`layout`] turns a scene into a flat list of [`Frame`]s in paint order, and
//! [`hit`] turns a click back into a node. How a box looks is one value,
//! [`Skin`], which layout never reads.
//!
//! - `lib.rs`: the model
//! - `rows.rs`: the rows of a [`List`], and which of them a filter leaves
//! - `wrap.rs`: a paragraph's lines
//! - `layout.rs`: where everything goes, and what is under a point

mod layout;
mod rows;
mod wrap;
#[cfg(test)]
mod tests;

pub use layout::{hit, layout, row, Frame, Hit, Layout, Region, FITS};
pub use rows::Rows;
pub use wrap::{Line, Piece};

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

// There is deliberately no `SceneId`. An earlier draft had one, plus a table on
// the `Editor` to resolve it, and both answered a question nobody asks: Lisp
// never names a scene, it names a *buffer*, and a buffer already has somewhere
// to keep one.

/// A node's place in the arena of the [`Scene`] that owns it.
///
/// **Not unique across the editor**, unlike every other id here, and the one
/// place this crate departs from `docs/gui.org`. The document asks for an
/// editor-wide integer on the model of `OverlayId`, but it also says a scene is
/// *built whole and swapped in* rather than mutated node by node — so Lisp
/// never names a node at all, except in the reply to a click or in the argument
/// to a scroll-into-view, and in both of those the scene is already known
/// because a buffer names it. An editor-wide counter would therefore buy
/// nothing and cost the arena its indexing.
pub type NodeId = usize;

/// A rendered bitmap, keyed exactly as `core::overlay::ImageId` keys one: this
/// is the same id, so a LaTeX preview already in the renderer's texture cache
/// can be dropped into a scene without being rasterised twice.
pub type ImageId = u64;

/// An integer Lisp chose. Rust does nothing with it except hand it back when a
/// click lands, which is the same contract an `OverlayId` has and for the same
/// reason: *an arbitrary Lisp value never has to survive a round trip through C
/// as printed source*. `i64` because that is the width an integer argument
/// arrives at `command_for` as.
pub type Tag = i64;

/// The tag of a block that goes to another part of its page, which is not one Lisp
/// chose: those count up from 1. What was clicked says where by [`Scene::goes`].
pub(crate) fn goes_tag(id: NodeId) -> Tag {
    -1 - id as Tag
}

/// A colour, as a number naming an entry of `face-list` — the same table
/// `HlKind` names, in the same order.
///
/// A plain integer rather than `zemacs_core::HlKind` itself, which is the one
/// deliberate looseness in this file. Taking the enum would mean depending on
/// core, and core is the crate that will *hold* scenes; the cycle costs more
/// than the type safety is worth. Core maps this back to an `HlKind` at the one
/// point it builds a scene, and a number naming no face is that crate's problem
/// to fall back from. Colours are named rather than given as RGB for the reason
/// an overlay's are: a scene follows a theme change for free.
pub type FaceId = u8;

/// The colours a page has that are not a face of the theme: they are made out of
/// its ground and its text, by whoever paints, so that a page is right on every
/// theme and says only what a thing is. Numbered far above the faces.
pub mod ink {
    use super::FaceId;
    /// The three strengths of text.
    pub const TEXT: FaceId = 200;
    pub const SECONDARY: FaceId = 201;
    pub const TERTIARY: FaceId = 202;
    /// The page's own ground, and those a shade off it: a card on it, a listing
    /// set into it, a control.
    pub const PAGE: FaceId = 203;
    pub const CARD: FaceId = 204;
    pub const SUNKEN: FaceId = 205;
    pub const CONTROL: FaceId = 206;
    /// A hairline.
    pub const LINE: FaceId = 207;
    /// Words on the accent.
    pub const ON_ACCENT: FaceId = 208;

    /// What Lisp calls them.
    pub const NAMES: [(&str, FaceId); 9] = [
        ("text", TEXT),
        ("secondary", SECONDARY),
        ("tertiary", TERTIARY),
        ("page", PAGE),
        ("card", CARD),
        ("sunken", SUNKEN),
        ("control", CONTROL),
        ("line", LINE),
        ("on-accent", ON_ACCENT),
    ];
}

/// A box in pixels. Half-open on both axes, as every range in this editor is:
/// the pixel at `x + w` belongs to whatever is next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    /// Whether a point is inside, `[x, x + w)` by `[y, y + h)`. A zero-width or
    /// zero-height rect contains nothing, which is what keeps an empty
    /// paragraph from swallowing clicks meant for the block behind it.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// The part of this that is inside `other`.
    pub fn within(self, other: Rect) -> Rect {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let w = (self.x + self.w).min(other.x + other.w) - x;
        let h = (self.y + self.h).min(other.y + other.h) - y;
        Rect { x, y, w: w.max(0), h: h.max(0) }
    }
}

/// How far a box may stretch, in the vocabulary Lisp writes it in.
///
/// Four cases, and they are enough for a centred measure with margins
/// (`Fill | Px | Fill` across a row), a two-column figure-plus-caption, and a
/// table row — while staying small enough to resolve in one walk down and one
/// back up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Length {
    /// Exactly this many pixels. Negative is treated as zero.
    Px(i32),
    /// A percentage of the parent's *content* box — inside its padding.
    Pct(u16),
    /// Share what is left over with the other `Fill` siblings, equally.
    Fill,
    /// As big as the content. The default, because most boxes are.
    #[default]
    Auto,
}

/// Which way a [`Block`] stacks its children, and — because they are the same
/// question — which axis is its main one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Dir {
    /// Down. Also names the vertical axis when one is being asked about.
    #[default]
    Column,
    /// Across. Also names the horizontal axis.
    Row,
}

/// Where the slack goes when something is narrower than the room it was given.
///
/// On a [`Block`] this moves the *children*, across the direction the block
/// stacks in — so a centred figure above its caption is a column with
/// `Center`. On a [`Node::Text`] it moves the *lines*, within the paragraph's
/// own width. Two different things aligning, and both are wanted: a document
/// that had to fake a centre with padding would have to know its own measure,
/// which is the one number a document should never have to hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    /// As large as there is room for, which only a box can be: the cards of a
    /// row, all as tall as the tallest.
    Stretch,
}

/// Where the slack goes *along* a block, when nothing in it grows to take it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Justify {
    #[default]
    Start,
    Center,
    End,
    /// Between the children, the first and the last against the edges.
    Between,
}

/// Four lengths, one to an edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Edges {
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub left: i32,
}

impl Edges {
    pub fn x(self) -> i32 {
        self.left + self.right
    }

    pub fn y(self) -> i32 {
        self.top + self.bottom
    }
}

impl From<i32> for Edges {
    fn from(n: i32) -> Self {
        Edges { top: n, right: n, bottom: n, left: n }
    }
}

/// Which of the editor's two typefaces a run is set in.
///
/// A scene exists because a page is not a grid of cells, and prose set in a
/// coding font is a grid of cells wearing a different hat. This is the field
/// that stops it being one.
///
/// # Two roles, not a font name
///
/// The obvious alternative — a `String` naming a family — is the wrong shape
/// for what is underneath. `crates/render` caches an *open face* per size,
/// weight and slant, and every dimension of that key is a short closed list
/// precisely so the cache has a number it cannot grow past. A name makes the
/// family dimension unbounded: a map keyed by whatever anybody typed, a config
/// naming a font that exists on the machine it was written on and not on the
/// next one, and a document that fails differently on every box. Two named
/// roles keep the bound arithmetic — it doubles, and it stays a number — and
/// keep "is that font installed" a question the renderer answers once at
/// startup rather than once per document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Family {
    /// The face every cell of every buffer is drawn in. What a *listing* is set
    /// in, and not a preference: a column of code lines up only if every
    /// character is the same width, so a source block in a scene asks for this
    /// by name.
    Mono,
    /// A proportional face — the one a reader would expect a paragraph in.
    ///
    /// The default, because a scene is a page. A run that wants the coding font
    /// says so; a run that says nothing is prose, which is what nearly every
    /// run in a document is.
    #[default]
    Prose,
    /// The face of the editor's own words, which a page may borrow for a label or
    /// a button: a sans, unless the theme has the chrome in something else.
    Ui,
}

/// How a run of text is set.
///
/// Everything a [`Measure`] implementation needs to pick a face and nothing
/// else: layout never interprets any of it, it only passes it through and asks
/// how wide the answer came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Style {
    /// Point size as a **percentage of the body size** — `200` is twice the
    /// prose around it, `100` is the prose itself.
    ///
    /// A percentage rather than a float for the reason `Overlay::scale` is one:
    /// the whole bridge to Lisp is integers and strings, and the renderer is
    /// going to snap it to one of a handful of rasterised sizes anyway.
    pub size: u16,
    pub bold: bool,
    pub italic: bool,
    /// Which typeface, of the three there are. See [`Family`].
    pub family: Family,
    /// `None` is the pane's own foreground.
    pub face: Option<FaceId>,
    /// `size` is of the editor's own words and not of the text of a file, which
    /// is larger. Every run of a [`Scene::app`] is, whatever its family, so that
    /// a word of code in a label is a label's size.
    pub chrome: bool,
    /// What is behind the words.
    pub ground: Ground,
    /// How far the baseline is lifted, in percent of the run's own ascent: the 4
    /// of 10⁴. It takes no part in the height of the line.
    pub rise: i8,
}

impl Style {
    /// This at `pct` percent of its size.
    pub fn smaller(self, pct: u16) -> Style {
        Style { size: (u32::from(self.size) * u32::from(pct) / 100).max(1) as u16, ..self }
    }
}

/// A small box behind a run, as wide as its words and a little more. In the text
/// and not a [`Block`], so that a paragraph of them wraps as words do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Ground {
    #[default]
    None,
    /// A word of code in a sentence: a shade off the page.
    Code,
    /// A tag or a badge, in a tint of the run's own colour.
    Chip,
    /// The name of a key.
    Key,
    /// A stretch marked out of what is round it, tight about its letters so that
    /// nothing moves: where two answers differ.
    Mark,
}

impl Ground {
    /// Points of air on each side of the words, and above and below them.
    pub(crate) fn pad(self) -> (i32, i32) {
        match self {
            Ground::None | Ground::Mark | Ground::Key => (0, 0),
            Ground::Code => (3, 0),
            Ground::Chip => (7, 2),
        }
    }
}

impl Default for Style {
    /// Body text: upright, unemphasised, the pane's colour, at the body size,
    /// in the proportional face. `size: 0` would be a legal `u16` and an
    /// illegal type size, so this is not something `#[derive(Default)]` could
    /// have got right — and the family is the same kind of decision, since the
    /// default a *page* wants is the opposite of the one the grid wants.
    fn default() -> Self {
        Self {
            size: 100,
            bold: false,
            italic: false,
            family: Family::Prose,
            face: None,
            chrome: false,
            ground: Ground::None,
            rise: 0,
        }
    }
}

/// A piece of a paragraph: a stretch of text set one way, or a bitmap sitting
/// on the line.
///
/// A run is not a box. Every run of a [`Node::Text`] is wrapped as a single
/// flow, so a bold word mid-sentence does not start a new line and a line break
/// may fall inside a run — see [`layout`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    Text {
        text: String,
        style: Style,
        /// Handed back when a click lands on *this run*, ahead of the tag of
        /// any block around it.
        ///
        /// A tag here as well as on a [`Block`] because the clickable thing
        /// inside a paragraph is a word: a link that had to be its own node
        /// would be its own box, and the first rule of a text node is that it
        /// is one flow.
        tag: Option<Tag>,
    },
    /// A bitmap **in a sentence** — `$x_1$`, an inline fragment, a badge.
    ///
    /// Not symmetry for its own sake. An inline equation works on the cell grid
    /// today because core's `Image` carries a `depth`, and a scene that could
    /// only put one in a box of its own would be a regression on the document
    /// this is being built for. So an image run wraps like a word, sits on the
    /// line's baseline, and hangs `depth` pixels below it — which is what stops
    /// a subscript floating above the text it belongs to.
    Image {
        image: ImageId,
        width: u32,
        height: u32,
        /// How far below the baseline the bitmap hangs, out of its `height`.
        /// `height - depth` is therefore how far above it rises, and both take
        /// part in setting the line's height.
        depth: u32,
        tag: Option<Tag>,
    },
    /// A shape out of an SVG file, as tall as the letters beside it and in the
    /// colour of its style.
    Icon {
        path: Arc<str>,
        style: Style,
        /// Turning, for as long as it is on the page: something is running.
        spin: bool,
        tag: Option<Tag>,
    },
    /// In the row of a [`List`]: the text of one of its cells. A cell whose text
    /// is one of `when` is drawn as that run instead, which is how a word in the
    /// data becomes a chip or an icon.
    ///
    /// With `around`, a cell too long to show is the part of it about what is typed in
    /// the page's [`Field`], with those words marked in that colour: what a search of a
    /// text found.
    Cell { col: u16, style: Style, when: Vec<(String, Run)>, around: Option<FaceId> },
    /// What is typed in the page's [`Field`], or its placeholder.
    Field { style: Style },
    /// How many rows the page's lists show.
    Tally { style: Style },
}

impl Run {
    /// The tag this run carries, whichever kind it is.
    pub fn tag(&self) -> Option<Tag> {
        match self {
            Run::Text { tag, .. } | Run::Image { tag, .. } | Run::Icon { tag, .. } => *tag,
            Run::Cell { .. } | Run::Field { .. } | Run::Tally { .. } => None,
        }
    }

    /// The same words at `pct` percent of their size.
    pub(crate) fn smaller(&self, pct: u16) -> Run {
        let mut out = self.clone();
        if let Run::Text { style, .. } | Run::Icon { style, .. } = &mut out {
            *style = style.smaller(pct);
        }
        out
    }

    /// How it is set, unless it is a picture.
    pub fn style(&self) -> Option<Style> {
        match self {
            Run::Text { style, .. }
            | Run::Icon { style, .. }
            | Run::Cell { style, .. }
            | Run::Field { style }
            | Run::Tally { style } => Some(*style),
            Run::Image { .. } => None,
        }
    }
}

/// Children stacked down or across, as a flexbox stacks them. The only container.
///
/// Every length but `border`'s is in pixels, or in points where the page is a
/// [`Scene::app`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Block {
    pub dir: Dir,
    /// In paint order, and in stacking order — they are the same order.
    pub children: Vec<NodeId>,
    pub width: Length,
    pub height: Length,
    /// What the size is held between, whatever `width` and `height` come to. A
    /// maximum of 0 is none.
    pub min: (i32, i32),
    pub max: (i32, i32),
    /// Inside the edges, taken out of the box before the children are placed.
    pub pad: Edges,
    /// Between children, never around them: `n` children have `n - 1` gaps. And
    /// between the lines of one that wraps.
    pub gap: i32,
    /// A row whose children go on to another line when there is no more room.
    pub wrap: bool,
    /// A row whose first child is at its right end: what is read first, and scrolled by
    /// the keys, beside a list that is drawn before it.
    pub reverse: bool,
    /// A column of rows whose children are its cells. Every row has the same columns,
    /// each as wide as what is in it until there is no room for all of them, and then a
    /// short one still is.
    pub table: bool,
    /// Where a child smaller than the block sits, *across* [`Block::dir`].
    pub align: Align,
    /// Where the children sit *along* it, when they leave room.
    pub justify: Justify,
    /// This block's share of the room its parent has left along the parent's own
    /// `dir`, on top of the size it has: `Fill` is a share of 1 and no size.
    pub grow: u16,
    /// Give way when its parent has too little room, down to `min`.
    pub shrink: bool,
    /// Out of the flow, over what is in it: this far from each edge of the parent
    /// that is given.
    pub place: Option<[Option<i32>; 4]>,
    /// Only there when the box it is in has at least, and at most, this much
    /// room across: a column of a wide window that a narrow one leaves out.
    pub above: i32,
    pub below: i32,
    /// Only there when the page's lists have no row to show.
    pub empty: bool,
    /// Its children scroll inside it, and it is as tall as it is.
    pub scroll: bool,
    /// What scrolls stays at its end when more arrives under it, until the reader has
    /// scrolled away from there: a conversation.
    pub stick: bool,
    /// What this part of the page is called, and the part a click here goes to. A box
    /// that goes somewhere is lit while that is what is being read.
    pub name: Option<Arc<str>>,
    pub goes: Option<Arc<str>>,
    /// What it looks like. `None` is nothing at all.
    pub skin: Option<Skin>,
    /// Handed back when a click lands on this block or on anything inside it
    /// that does not carry a nearer one.
    ///
    /// On the block as well as on a [`Run`] because a figure with its caption,
    /// a problem card and a pill are all *boxes*: a tag only on runs would
    /// leave every one of them cold everywhere except on its words.
    pub tag: Option<Tag>,
    /// One of the things the keyboard goes between, and activates by its tag.
    pub item: bool,
    /// What a tooltip says after the pointer has rested on it.
    pub help: Option<Arc<str>>,
}

/// How a box is painted: everything about it that layout does not ask.
///
/// One value in one field, and painted in one place (`Renderer::draw_skin`), so
/// that what a box can look like may grow without the tree or the layout
/// hearing of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Skin {
    pub background: Option<FaceId>,
    /// Percent of `background` over the ground the box is on. 0 is all of it.
    pub tint: u8,
    /// A line around the edge, of the look's width, inside the box's own rect. It
    /// takes no part in layout: `pad` is what keeps the children clear of it.
    pub border: Option<FaceId>,
    pub corners: Corners,
    /// Edges lit on one side and dark on the other, whatever the look's lines are.
    pub bevel: Option<Bevel>,
    /// How far off the page it stands, in points, which is what its shadow says.
    pub lift: u8,
    /// This is a strip of tabs or segments, and the child by this number is the
    /// current one. The mark slides from one to the next.
    pub strip: Option<(Strip, u16)>,
    /// The rest of what CSS can say of a box: gradients, shadows, glass, a turn, a
    /// change that takes its time. A box that has one has its ground and its line in
    /// it too, and not above, so that a hover may change any of them. The renderer's
    /// `art.rs` draws it.
    pub style: Option<Arc<zemacs_paint::Style>>,
}

/// Which way a box with two-toned edges goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bevel {
    /// Out of the page, as something to press does.
    Raised,
    /// Into it, as something to write in does.
    Sunken,
}

/// How round a box is, by what it is: the theme's look has the number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Corners {
    #[default]
    Square,
    /// A panel on the page.
    Card,
    /// A button, a field, a row in a card.
    Control,
    /// As round as it is tall, unless the look has no curves at all.
    Pill,
}

/// What marks the current child of a strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Strip {
    /// What the look marks a tab with.
    Tabs,
    /// A raised block, always: a choice of one of a few.
    Segments,
}

/// Rows out of a table, all the same height and drawn from one template, of which
/// only those on screen are ever laid out.
///
/// The one node that is not a box with a fixed content. Rows as nodes would be
/// thirty thousand of them for LeetCode's list, printed by Lisp, read back and
/// measured for every letter typed into its filter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    /// Which table, by Lisp's number for it, and its rows, which core fills in.
    pub table: i64,
    pub rows: Arc<Rows>,
    /// Which rows are shown, by number and in order.
    pub shown: Arc<[u32]>,
    /// The node one row is drawn from, in which [`Run::Cell`] is that row's text.
    pub template: NodeId,
    pub height: i32,
    /// The columns the words of the page's [`Field`] are looked for in, those that
    /// count for most first. None is a list the field does not filter.
    pub search: Vec<u16>,
    /// Kept only where column `.0` is one of `.1`.
    pub keep: Vec<(u16, Vec<String>)>,
    /// Handed back with the row's number.
    pub tag: Option<Tag>,
}

/// One of the things a scene is made of.
///
/// A new kind is a size in `layout::Ctx::measure`, a frame in `place`, and an arm
/// in the renderer's `draw_node`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    /// Children stacked down or across, with a look. The only container.
    Block(Block),
    /// A paragraph: one or more [`Run`]s wrapped as a *single* flow. Of no more
    /// than `lines` lines, if that is not 0, the last ending in an ellipsis; each of
    /// them `leading` percent taller than its letters need. With `fit`, set smaller
    /// where its longest word would not go on a line whole, as a heading should be.
    Text { runs: Vec<Run>, align: Align, lines: u16, leading: u16, fit: bool },
    /// A bitmap by [`ImageId`], at block level — a figure. An image *in a
    /// sentence* is not this, it is a [`Run::Image`].
    ///
    /// `crates/render` has the texture; this has the size, because layout has
    /// to know how much room to leave and cannot ask a texture it has never
    /// seen.
    Image {
        image: ImageId,
        width: u32,
        height: u32,
        /// Carried so that one `Image` from core drops into either position
        /// without being re-measured, and **inert here**: depth is a distance
        /// from a baseline, and a figure standing in a column of its own has no
        /// baseline to hang from. A block image's box is `width` by `height`.
        depth: u32,
    },
    /// A fixed gap or a rule: a box with a size and maybe a colour, no
    /// children. This is how a scene says "space here" without an empty
    /// paragraph, which would be a paragraph of no lines and therefore of no
    /// height at all.
    Rect { w: Length, h: Length, fill: Option<FaceId> },
    /// A drawing, in a box of a stated size as a rule is. What is in it, and what the
    /// pointer does there, is `zemacs_paint`'s and the renderer's.
    Canvas { w: Length, h: Length, canvas: Arc<zemacs_paint::Canvas> },
    List(List),
    /// Where the text of the buffer that shows the page is drawn, and edited with every
    /// key an editor has: what a chat application calls its input. As tall as the text is,
    /// between `least` and `most` rows, and then it scrolls. `hint` is there while it is
    /// empty. A page has one or none.
    TextArea { least: u16, most: u16, hint: Arc<str> },
}

/// The one line of text a page can be typed into: a filter.
///
/// Kept here and answered by core, so that a letter and the rows it leaves are on
/// screen in the same frame, with Lisp told afterwards. Drawn wherever a
/// [`Run::Field`] is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub text: String,
    /// A byte offset into `text`.
    pub caret: usize,
    pub placeholder: String,
    /// The keyboard is in it.
    pub active: bool,
    /// Called with the text each time it changes.
    pub tag: Option<Tag>,
}

/// A whole document: an arena of nodes, the one they hang from, and how far
/// down it has been scrolled.
///
/// The arena rather than `Box`ed children because a [`Frame`] has to name the
/// node it came from and a click has to name it back, and an index is the only
/// name a tree of owned boxes can give out that survives being handed to
/// another crate.
///
/// A scene is built once and swapped in whole. There is deliberately no way to
/// mutate a node after it is pushed: the alternative — change this node, now
/// this one — is the API that makes every caller hold ids it has to keep in
/// step with the document.
///
/// # Why it is `Clone` and `PartialEq`
///
/// Because a scene travels to core inside an `EditorCommand`, and every command
/// is cloned on its way from a key to `apply` while half of core's test suite
/// compares them.
///
/// # How a stale layout is noticed
///
/// By [`Scene::stamp`], which is a new number after every change that could move a
/// box. There is no such change outside this file, since the nodes are private;
/// and a copy keeps the number, being the same document. Scrolling, or choosing a
/// row, is not one: nothing is laid out for those.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    nodes: Vec<Node>,
    root: Option<NodeId>,
    stamp: u64,
    built: u64,
    /// An application's page and not a document's: lengths are in points, padding
    /// has the look's density, and the page has the whole of its window.
    app: bool,
    field: Option<Field>,
    /// How far the page has scrolled, in **pixels**, positive being down: the
    /// first [`Block::scroll`] in it, or the whole of a page that has none.
    pub scroll: i32,
    /// The same for the other regions, by their number.
    pub scrolls: Vec<i32>,
    /// Which of the items the keyboard is on, and whether it is yet to be brought
    /// into view, which takes a laid-out page and so a renderer.
    pub selected: Option<usize>,
    pub follow: bool,
    /// The named parts that are yet to be brought to the top, for the same reason, and how
    /// many lines of what is before each are to stay above it.
    pub go: Vec<(Arc<str>, i32)>,
    /// Where each region was when it was last seen at its end, or -1 when it was not.
    /// One that has not been moved since is there still: see [`Layout::scrolled`].
    rests: Vec<i32>,
    area: Option<NodeId>,
    /// Some cell is an excerpt about what is typed.
    echoes: bool,
    links: bool,
}

impl PartialEq for Scene {
    fn eq(&self, other: &Self) -> bool {
        let parts = |s: &Self| (s.root, s.app, s.scroll, s.selected);
        parts(self) == parts(other) && self.field == other.field && self.nodes == other.nodes
    }
}

impl Eq for Scene {}

impl Scene {
    /// Add a node and answer its id.
    ///
    /// Children are pushed before the parent that names them, which is the only
    /// discipline the arena asks for and the only one a builder walking a Lisp
    /// form bottom-up can accidentally keep.
    pub fn push(&mut self, node: Node) -> NodeId {
        self.changed();
        match &node {
            Node::TextArea { .. } => self.area = self.area.or(Some(self.nodes.len())),
            Node::Block(b) => self.links |= b.goes.is_some(),
            Node::Text { runs, .. } => {
                self.echoes |= runs.iter().any(|r| matches!(r, Run::Cell { around: Some(_), .. }));
            }
            _ => {}
        }
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    /// The part of the page a click on something tagged `tag` goes to, if it is one of
    /// those that go somewhere and not one of Lisp's.
    pub fn goes(&self, tag: Tag) -> Option<&Arc<str>> {
        match self.node(usize::try_from(-1 - tag).ok()?)? {
            Node::Block(b) => b.goes.as_ref(),
            _ => None,
        }
    }

    /// Whether anything on it does.
    pub fn has_links(&self) -> bool {
        self.links
    }

    /// The [`Node::TextArea`] of the page, if it has one.
    pub fn area(&self) -> Option<NodeId> {
        self.area
    }

    /// Name the node everything hangs from. A scene without one lays out to
    /// nothing rather than to a panic — it is what a scene under construction
    /// looks like.
    pub fn set_root(&mut self, root: NodeId) {
        self.changed();
        self.root = Some(root);
    }

    pub fn root(&self) -> Option<NodeId> {
        self.root
    }

    pub fn app(&self) -> bool {
        self.app
    }

    pub fn set_app(&mut self, app: bool) {
        self.changed();
        self.app = app;
    }

    /// An id naming no node is `None` rather than a panic, everywhere: ids
    /// reach this crate from arithmetic in Lisp, and the same reasoning that
    /// makes `Overlays::edit` silent about an unknown handle applies here.
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id)
    }

    /// Every node, to be changed in place: for sizes only core knows.
    pub fn nodes_mut(&mut self) -> &mut [Node] {
        self.changed();
        &mut self.nodes
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The same for two scenes only if they lay out alike.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// The same for two scenes only if their nodes are the same, whatever is typed
    /// in them: what the layout of one row of a list depends on.
    pub fn built(&self) -> u64 {
        self.built
    }

    fn changed(&mut self) {
        self.relaid();
        self.built = self.stamp;
    }

    /// Something moved that is not a node.
    fn relaid(&mut self) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        self.stamp = NEXT.fetch_add(1, Ordering::Relaxed);
    }

    // --- what the reader does to a page ------------------------------------

    /// Take over from the page this one replaces: the place, the row and what was
    /// typed, unless this one says. A page is built whole and swapped in, and
    /// something arriving on it must not move the reader.
    pub fn take_over(&mut self, old: Scene) {
        self.scroll = old.scroll;
        self.scrolls = old.scrolls;
        self.rests = old.rests;
        self.follow = old.follow;
        self.go.splice(0..0, old.go);
        if self.selected.is_none() {
            self.selected = old.selected;
        }
        if let (Some(new), Some(old)) = (&mut self.field, old.field) {
            if new.text.is_empty() {
                (new.text, new.caret) = (old.text, old.caret);
            }
            new.active |= old.active;
        }
        self.filter();
    }

    /// How far region `n` of the page has scrolled.
    pub fn scrolled(&self, n: usize) -> i32 {
        match n {
            0 => self.scroll,
            n => self.scrolls.get(n - 1).copied().unwrap_or(0),
        }
    }

    pub fn scroll_to(&mut self, n: usize, to: i32) {
        match n {
            0 => self.scroll = to,
            n => {
                self.scrolls.resize(self.scrolls.len().max(n), 0);
                self.scrolls[n - 1] = to;
            }
        }
    }

    /// Where region `n` was when it was last at its end.
    pub(crate) fn rested(&self, n: usize) -> i32 {
        self.rests.get(n).copied().unwrap_or(0)
    }

    /// Region `n` is at `to`, which is the end of it or is not.
    pub fn rest(&mut self, n: usize, to: i32, end: bool) {
        self.scroll_to(n, to);
        // One nobody has looked at yet is at its end, so that a conversation opens there.
        self.rests.resize(self.rests.len().max(n + 1), 0);
        self.rests[n] = if end { to } else { -1 };
    }

    pub fn field(&self) -> Option<&Field> {
        self.field.as_ref()
    }

    pub fn set_field(&mut self, field: Field) {
        self.field = Some(field);
        self.filter();
    }

    /// Put the keyboard in the field, or take it out.
    pub fn focus_field(&mut self, on: bool) {
        if let Some(field) = &mut self.field {
            field.active = on;
        }
    }

    /// Change what is typed, and with it the rows that are left. The first of them
    /// is chosen, and the page goes to its top.
    pub fn type_in(&mut self, edit: impl FnOnce(&mut Field)) {
        let Some(field) = &mut self.field else { return };
        let was = field.text.clone();
        edit(field);
        if field.text != was {
            (self.scroll, self.selected) = (0, self.selected.map(|_| 0));
        }
        let other = field.text != was;
        self.filter();
        if other && self.echoes {
            self.built = self.stamp;
        }
    }

    /// Work out which rows every list shows.
    pub fn filter(&mut self) {
        self.relaid();
        let words = self.field.as_ref().map_or("", |f| &f.text);
        for node in &mut self.nodes {
            if let Node::List(list) = node {
                let words = if list.search.is_empty() { "" } else { words };
                list.shown = list.rows.filter(words, &list.search, &list.keep).into();
            }
        }
    }

    /// The rows of table `id` are these now: whichever list shows it has them.
    pub fn set_rows(&mut self, id: i64, rows: &Arc<Rows>) {
        let mut mine = false;
        for node in &mut self.nodes {
            if let Node::List(list) = node {
                if list.table == id {
                    list.rows = rows.clone();
                    mine = true;
                }
            }
        }
        if mine {
            self.filter();
            // The rows that were drawn say what the old ones did.
            self.built = self.stamp;
        }
    }

    /// How many rows the lists show.
    pub fn tally(&self) -> usize {
        self.nodes.iter().map(|n| if let Node::List(l) = n { l.shown.len() } else { 0 }).sum()
    }

    /// The items in the order they are on the page: the node each is, and which of
    /// its rows for a list. Nodes are pushed in document order, so a walk of the
    /// arena is one of the page.
    fn items(&self) -> impl Iterator<Item = (NodeId, usize)> + '_ {
        self.nodes.iter().enumerate().filter_map(|(id, n)| match n {
            Node::Block(b) if b.item => Some((id, 1)),
            Node::List(l) if l.tag.is_some() => Some((id, l.shown.len())),
            _ => None,
        })
    }

    /// How many items there are, a list's rows being one each.
    pub fn count(&self) -> usize {
        self.items().map(|(_, c)| c).sum()
    }

    /// The item by this number: its node, and which of a list's rows.
    pub fn item(&self, mut n: usize) -> Option<(NodeId, usize)> {
        for (id, count) in self.items() {
            if n < count {
                return Some((id, n));
            }
            n -= count;
        }
        None
    }

    /// The number of the item that `node` is, or whose `row` this is.
    pub fn item_number(&self, node: NodeId, row: usize) -> Option<usize> {
        let mut before = 0;
        for (id, count) in self.items() {
            if id == node {
                return (row < count).then_some(before + row);
            }
            before += count;
        }
        None
    }

    /// Go to item `n`, or as near as there is one, and bring it into view.
    pub fn select(&mut self, n: i64) {
        let count = self.count();
        if count > 0 {
            self.selected = Some(n.clamp(0, count as i64 - 1) as usize);
            self.follow = true;
        }
    }

    /// What activating item `n` says: its tag, and a list's row by its number in
    /// the table.
    pub fn says(&self, n: usize) -> Option<(Tag, Option<u32>)> {
        let (id, row) = self.item(n)?;
        match self.node(id)? {
            Node::Block(b) => Some((b.tag?, None)),
            Node::List(l) => Some((l.tag?, l.shown.get(row).copied())),
            _ => None,
        }
    }
}

/// What layout asks a font, and the display.
///
/// `crates/render` implements this over the faces it already opens, so a scene
/// adds no second font stack. The test suite implements it as eight pixels a
/// character, which is what makes every wrapping test in this crate readable as
/// arithmetic rather than as a screenshot.
///
/// An image run is not asked about: it carries its own width, height and depth,
/// which is why this trait did not grow a third method when inline images
/// arrived.
///
/// # Both methods take the whole [`Style`], and that includes [`Family`]
///
/// The proportional face is a *different font file* from the monospace one, so
/// two runs of the same string at the same size can measure differently and
/// sit on different baselines. Every caller here already passes the style
/// through untouched, which is what made adding a family a field rather than a
/// parameter — but an implementation that ignores it will lay a document out
/// in one face and paint it in another, and nothing downstream can notice.
pub trait Measure {
    /// Advance width of `text` set in `style`, in pixels and fractions of one:
    /// a line is added up exactly and rounded where something on it is drawn.
    ///
    /// **Must equal the sum of the advances of its words and of the blanks
    /// between them**, because that is what a line is put together from here: the
    /// layout measures those one at a time, joins neighbours into one piece, and
    /// the painter has to end that piece where the layout said. It does by
    /// stepping over the same parts. *Within* a word the letters need not add up,
    /// and in a proportional face they do not, since a designer tucks some of them
    /// together.
    fn advance(&self, text: &str, style: Style) -> f32;
    /// Line height and ascent for `style`, in pixels — in that order.
    fn line(&self, style: Style) -> (i32, i32);
    /// `n` points in pixels, and `n` points of padding, of which a dense look has
    /// less. Only asked for a [`Scene::app`], and for the little that a chip adds.
    fn pt(&self, n: i32) -> i32 {
        n
    }
    /// How tall the buffer's own text is, in a [`Node::TextArea`] of that many rows at
    /// the least. The text and where it wraps are not this crate's to see.
    fn area(&self, least: u16) -> i32 {
        i32::from(least) * self.line(Style { family: Family::Mono, ..Style::default() }).0
    }
    fn air(&self, n: i32) -> i32 {
        self.pt(n)
    }
}

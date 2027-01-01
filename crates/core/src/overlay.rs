//! Ranges that survive editing, carrying something to draw.
//!
//! A [`Span`](crate::Span) is a fact about one revision of the text: the syntax
//! thread hands back a fresh set every time the buffer changes, and anything
//! that wanted to keep one would have to recompute it. An *overlay* is the other
//! kind of annotation — put there deliberately, by a command rather than by a
//! parser, and expected to still be over the same words after you type in front
//! of it. That is a marker pair, so this module is [`marker::adjust_pos`] twice
//! plus a payload, and nothing else.
//!
//! # There are no text properties
//!
//! Emacs has both overlays and text properties, and the difference is history:
//! properties live *in* the buffer's string data, which is why they survive a
//! copy into the kill ring and why `insert` inherits them. Neither of those is
//! worth a second mechanism here — a rope of `char`s is what makes every offset
//! in the API a character index, and threading a property list through
//! `Rope::insert` would give that up to buy an inheritance rule most configs
//! turn off. One mechanism, and it is this one.
//!
//! # What an overlay carries
//!
//! Only what the *renderer* has to know: a face, a background, a substituted
//! string, an image, and — since typesetting arrived — how big and how heavy the
//! type is. Everything else a config wants to hang off an overlay — an avy
//! hint's target, a diagnostic's message, a closure — stays in the Lisp image,
//! in a hash table keyed by the same handle. That is the boundary rule working
//! as intended: Rust owns the storage the frame reads, Lisp owns the property
//! list, and an arbitrary Lisp value never has to survive a round trip through C
//! as printed source.
//!
//! # Cells and lines
//!
//! The payloads split in two, and the split is the one thing to understand here.
//! Most of them are about the *cells* a range covers: a face recolours them, a
//! `display` string replaces them, `bold` and `italic` change which face
//! rasterises them. Four are about the *lines* the range touches, whole:
//! [`Overlay::fold`] makes them stop occupying rows, [`Overlay::line_background`]
//! paints a band the width of the pane behind them,
//! [`Overlay::line_prefix`] pushes their text in and draws something in the gap,
//! and [`Overlay::gutter`] marks them without moving anything.
//! [`Overlay::scale`] is written as a cell payload and behaves as a line one —
//! see its own note, which is the only surprising thing in this file.
//!
//! Nothing here decides *what* gets which. A level-1 heading being 1.5× and bold
//! is policy, and policy is Lisp's; this is the vocabulary it says it in.
//!
//! ponytail: colours are named from `face-list` rather than given as RGB, so an
//! overlay follows a theme change and no new colour vocabulary exists. An
//! overlay wanting a colour no face has must `set-syntax-color` a spare face
//! first; the upgrade path is a primitive taking three floats, the shape
//! `set-background` already has.

use std::cell::RefCell;

use crate::marker::{adjust_pos, Insertion};
use crate::video::Film;
use crate::HlKind;

/// An overlay as Lisp holds it — a plain integer, like a marker handle, and
/// unique across every buffer so one can never be mistaken for another's.
pub type OverlayId = u64;

/// A rendered bitmap, keyed by what produced it. See [`Image`].
pub type ImageId = u64;

/// A bitmap an overlay can put in the text.
///
/// Pixels rather than a path: the only producer is `zemacs-latex`, which hands
/// back RGBA it has already decoded, and writing it out only for the renderer to
/// read it back would be two syscalls to avoid holding a few hundred KB that the
/// renderer is about to upload anyway. The disk cache that *does* exist lives one
/// layer down, in `zemacs-latex`, where it belongs.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Pixels the image descends *below* the text baseline, so an inline
    /// fragment sits on the line rather than floating above it.
    pub depth: u32,
    /// `width * height * 4`, `R G B A`, straight (not premultiplied) alpha.
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Image {
    /// Without this, one `{:?}` of a failed assertion prints a megabyte of
    /// pixel values.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Image")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("depth", &self.depth)
            .finish_non_exhaustive()
    }
}

/// One overlay: a char range plus what to do with it.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    pub id: OverlayId,
    /// Char offsets, `start < end` always — an overlay whose text is deleted is
    /// deleted with it rather than lingering as a zero-width one.
    pub start: usize,
    pub end: usize,
    /// Foreground, named from `face-list`. `None` leaves the syntax colour.
    pub face: Option<HlKind>,
    /// Background, from the same table. `None` leaves the pane's.
    pub background: Option<HlKind>,
    /// Foreground as a literal colour, outranking [`Overlay::face`] where both
    /// are set — and the exception the ponytail note at the top of this file
    /// named, arriving for the one producer that cannot use the rule.
    ///
    /// A face name follows a theme change, which is why everything a *config*
    /// puts on a buffer says one. A terminal's grid is 24-bit colour chosen by
    /// the child: `face-list` has no word for `#5f8700`, there is no theme
    /// change that should move it, and the frozen scrollback has to be the same
    /// colours the live grid was drawing a moment earlier. So this pair is
    /// written by `zemacs-app`'s terminal and by nothing else; no `OverlayEdit`
    /// carries it, so Lisp still speaks only in face names.
    pub fg_rgb: Option<[f32; 3]>,
    /// Background, same rule, outranking [`Overlay::background`].
    pub bg_rgb: Option<[f32; 3]>,
    /// Drawn *instead of* the covered text — org-modern bullets, org-appear,
    /// ghost text. The cells are replaced, so wrapping and the cursor follow.
    pub display: Option<String>,
    /// Drawn instead of the covered text, as a bitmap.
    pub image: Option<ImageId>,
    /// Type size for the covered run, as a **percentage of the body size**:
    /// `Some(150)` is one and a half times the text around it, `None` and
    /// `Some(100)` are the body size itself.
    ///
    /// A percentage rather than a float because the whole overlay bridge is
    /// integers and strings — see `command_for` in `zemacs-lisp` — and because
    /// the renderer is going to snap it to one of a handful of steps anyway, for
    /// which an exact float was never the input.
    ///
    /// **This is written per run and behaves per line.** A scaled cell is wider
    /// as well as taller, and every piece of layout downstream — where a line
    /// wraps, which column the cursor is in, which character a click lands on —
    /// counts in whole cells of one width. Letting a run carry its own advance
    /// would mean a per-line table of pixel offsets and rewriting all of that in
    /// pixels; instead the *widest scale claimed by any overlay touching a line*
    /// sets that line's cell, and the grid stays a grid. That is what a heading
    /// wants anyway, and it is the only reading under which the line the cursor
    /// is on and the line the renderer drew agree about where column 12 is.
    ///
    /// ponytail: so a scaled run in the middle of a body line enlarges the whole
    /// line rather than a word. Ceiling: `*this* word bigger`, which nothing has
    /// asked for. Upgrade path is the per-line advance table `draw_image`
    /// already names for its own horizontal reflow — one table, both problems.
    pub scale: Option<u16>,
    /// Real weight, not a colour. `None` leaves whatever an earlier overlay or
    /// the syntax highlight decided; `Some(false)` says upright *deliberately*,
    /// which is how a later overlay takes an earlier one's bold off.
    ///
    /// The reason [`HlKind`]'s markup faces carry emphasis as colour is that the
    /// renderer used to open exactly one font face. It opens more than one now,
    /// and this is the attribute that lifted it.
    pub bold: Option<bool>,
    /// Real slant. Same tri-state as [`Overlay::bold`], same reason.
    pub italic: Option<bool>,
    /// A band across the **whole pane**, behind every line this overlay touches,
    /// named from `face-list` like every other colour here.
    ///
    /// Not the same as [`Overlay::background`], and the difference is the point:
    /// a background paints the cells the range covers, so a source block drawn
    /// with one is a stripe as ragged as its text. This paints the line, edge to
    /// edge, so the block reads as a block. Emacs needs a stretch display
    /// property and a `:extend`ed face to say the same thing.
    pub line_background: Option<HlKind>,
    /// A hairline across the whole pane, over the line this overlay starts on, in the
    /// colour of the one between two windows: where a part of a page that is text
    /// begins, a cell of a notebook.
    pub line_rule: bool,
    /// A bar of this colour down the left edge of the pane, beside every row of every
    /// line this overlay touches: the part of such a page that is in hand. Not a mark in
    /// [`Overlay::gutter`], which is one letter on one row and leaves a wrapped line, a
    /// tall one and a picture with a gap beside them.
    pub line_bar: Option<HlKind>,
    /// Drawn in the left margin of every row of every line this overlay touches,
    /// with the line's own text pushed right by exactly its width.
    ///
    /// Emacs' `line-prefix` and `wrap-prefix` collapsed into one, because the
    /// case that wants either — a quote bar, an indented source block — wants
    /// the continuation rows to line up too, and two properties that are always
    /// set together are one property.
    pub line_prefix: Option<String>,
    /// Drawn in the **gutter**, beside the line number, and the text does not
    /// move. Emacs' fringe, in the one spare column [`crate::Settings`] already
    /// reserves between the numbers and the text.
    ///
    /// The difference from [`Overlay::line_prefix`] is the whole reason this
    /// exists, and it is not cosmetic: a prefix pushes its line right by its own
    /// width, so a *sparse* mark — one line in fifty wearing an error dot — takes
    /// that line out of alignment with the code around it, and the indentation
    /// you are reading is a lie. A quote bar wants the indent because it marks a
    /// whole passage; a diagnostic marks one line and must not.
    ///
    /// One cell, on the line's first row only. A buffer with no gutter has
    /// nowhere to put it and so does not draw it — there is no margin to draw in,
    /// and stealing a column of text would be the bug this property was added to
    /// fix.
    pub gutter: Option<String>,
    /// What colour [`Overlay::gutter`] is drawn in, when it is not the text's.
    /// `face` colours both, which is right for a diagnostic and wrong for a
    /// breakpoint: its dot is red and its line is still code.
    pub gutter_face: Option<HlKind>,
    /// What the pointer resting on this overlay says — Emacs' `help-echo`,
    /// spelled the same way and meaning the same thing.
    ///
    /// The one property here that is **not drawn**. Everything else on this
    /// struct is a fact about pixels the renderer needs every frame; this is a
    /// fact about *the pointer*, read once when it stops somewhere, and it is on
    /// the overlay rather than in a table of its own for the reason the mark is:
    /// an overlay slides when you type above it and dies with the text it was
    /// about, so a message hung here cannot come to describe a different line.
    /// The alternative — core asking Lisp "what is at line 40" on hover — is a
    /// round trip on the one path that must not have one, and it re-derives from
    /// a table what the overlay already knows.
    ///
    /// Not `display`, which replaces the cells it covers, and not an
    /// `after-string`, which does not exist and would be the wrong shape anyway:
    /// a hover message is transient and lives at the pointer, and an
    /// `after-string` is permanent and lives at the end of a line.
    pub help_echo: Option<String>,
    /// The path of an SVG drawn over these cells in the text's own colour.
    ///
    /// Not [`Overlay::image`], which is a bitmap somebody rasterised at one size
    /// in the colours it was drawn in, and which takes the rows it needs. An
    /// icon is a *shape*: the renderer cuts it at the size of the type it is
    /// beside and inks it in the face, so it follows a zoom and a theme the way
    /// a letter does, and a line with one on it is as tall as one without.
    pub icon: Option<std::sync::Arc<str>>,
    /// A film drawn in place of the covered text, or under its last line. Written
    /// by [`EditorCommand::Video`](crate::EditorCommand::Video).
    pub film: Option<Box<Film>>,
    /// **Hide the lines after this overlay's first one.** The one payload here
    /// that is about *lines* rather than about cells, and the whole of code
    /// folding: everything else an overlay carries replaces some characters with
    /// something else the same shape, and a fold makes rows stop existing.
    ///
    /// The line `start` falls on stays drawn — that is the headline, the `fn`
    /// signature, the `{` — and carries an indicator; every line after it up to
    /// `end` is skipped by the renderer *and* stepped over by `j`. See
    /// [`fold_hiding`], which is the one predicate both sides ask.
    pub fold: bool,
    /// **Take these lines off the screen altogether**, the overlay's first one
    /// with them and with nothing left to say so: the `#+end_abstract` under an
    /// abstract that is drawn as one. See [`Hide`].
    pub hide: Hide,
    /// A rule under the covered text, and one through it, in the text's colour.
    pub underline: bool,
    pub strike: bool,
    /// A wavy line under the covered text, in this face's colour and not the text's:
    /// something is wrong here, as every editor says it.
    pub wave: Option<HlKind>,
    /// The covered text on a rounded tab of this face's colour: a tag, a keyword.
    pub badge: Option<HlKind>,
    /// How the covered text is set on a page that is a sheet, where a piece of a
    /// line can be in the editor's own face, a chip, or against the right edge.
    /// Boxed, as few overlays have one and there may be thousands. See
    /// [`CellLook`](crate::CellLook).
    pub cell: Option<Box<crate::CellLook>>,
    /// Where the lines this overlay touches sit between the margins. A fact about
    /// the line like [`Overlay::scale`], and pixels rather than spaces, so a
    /// centred title stays centred at every size.
    pub align: Option<Align>,
    /// Columns that every row of the line but its first starts further in: what
    /// keeps the second row of a list item out from under its bullet.
    pub hang: Option<u16>,
    /// A box the width of the text, behind every line this overlay touches.
    pub panel: Option<Panel>,
    /// Who wins where two overlays claim the same thing: the higher one, and among
    /// equals the newer, which is what everything is that does not say.
    pub priority: i32,
    /// Whether the cursor goes in here. See [`Intangible`].
    pub intangible: Intangible,
    /// Where [`Overlay::image`] goes. A picture beside its text rather than
    /// instead of it is how a figure sits on a caption that can still be typed in.
    pub place: ImagePlace,
}

/// Markup drawn as something else, which the cursor treats as what it is drawn as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Intangible {
    #[default]
    No,
    /// Not there: the cursor steps over it, Backspace stops against it, and `cc` and
    /// `d0` leave it alone. A caption's `#+caption:`, which is no part of what is
    /// typed, or the padding of a table.
    Yes,
    /// One thing, as wide as one letter: the cursor sits on it and steps past it, and
    /// an edit takes all of it or nothing. A reference drawn as its number.
    Atom,
}

/// Whether an overlay's lines are drawn at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hide {
    #[default]
    No,
    /// Not drawn, and `j` steps over them.
    Yes,
    /// The same, and they belong to the drawn line above them: `o` there opens a
    /// line after these and not between. A figure's file name under its caption is
    /// one of those, and the `#+end_` under a block's last line is not.
    WithAbove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Center,
    Right,
}

/// See [`Overlay::panel`]. The ground is a tint of `face`, and `bar` a stripe of
/// the colour itself down the left edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    pub face: HlKind,
    pub bar: bool,
}

/// See [`Overlay::place`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImagePlace {
    /// Over the covered text.
    #[default]
    In,
    /// On rows of its own, before the text of the overlay's first line.
    Above,
    /// ... and after that of its last.
    Under,
}

impl Overlay {
    fn new(id: OverlayId, start: usize, end: usize) -> Self {
        Self {
            id,
            start,
            end,
            face: None,
            background: None,
            fg_rgb: None,
            bg_rgb: None,
            display: None,
            image: None,
            scale: None,
            bold: None,
            italic: None,
            line_background: None,
            line_rule: false,
            line_bar: None,
            line_prefix: None,
            gutter: None,
            gutter_face: None,
            help_echo: None,
            icon: None,
            film: None,
            fold: false,
            hide: Hide::No,
            underline: false,
            strike: false,
            wave: None,
            badge: None,
            cell: None,
            align: None,
            hang: None,
            panel: None,
            priority: 0,
            intangible: Intangible::No,
            place: ImagePlace::In,
        }
    }

    /// Set the one attribute `edit` names, whichever overlay it says it is for.
    /// The two edits that take overlays away are the table's, not an overlay's.
    pub(crate) fn put(&mut self, edit: OverlayEdit) {
        match edit {
            OverlayEdit::Face(_, k) => self.face = k,
            OverlayEdit::Background(_, k) => self.background = k,
            OverlayEdit::Display(_, s) => self.display = s,
            OverlayEdit::Image(_, i) => self.image = i,
            // 100% is the body size, which is what "no scale" already means —
            // folded here so the renderer never has to ask the question twice.
            OverlayEdit::Scale(_, s) => self.scale = s.filter(|&s| s != 100),
            OverlayEdit::Bold(_, b) => self.bold = b,
            OverlayEdit::Italic(_, i) => self.italic = i,
            OverlayEdit::LineBackground(_, k) => self.line_background = k,
            OverlayEdit::LineRule(_, on) => self.line_rule = on,
            OverlayEdit::LineBar(_, k) => self.line_bar = k,
            OverlayEdit::LinePrefix(_, s) => self.line_prefix = s,
            OverlayEdit::Gutter(_, s) => self.gutter = s,
            OverlayEdit::GutterFace(_, k) => self.gutter_face = k,
            OverlayEdit::HelpEcho(_, s) => self.help_echo = s,
            OverlayEdit::Icon(_, p) => self.icon = p,
            OverlayEdit::Fold(_, f) => self.fold = f,
            OverlayEdit::Hide(_, h) => self.hide = h,
            OverlayEdit::Underline(_, on) => self.underline = on,
            OverlayEdit::Strike(_, on) => self.strike = on,
            OverlayEdit::Wave(_, k) => self.wave = k,
            OverlayEdit::Badge(_, k) => self.badge = k,
            OverlayEdit::Cell(_, edit) => self.cell.get_or_insert_default().put(edit),
            OverlayEdit::Align(_, a) => self.align = a,
            OverlayEdit::Hang(_, n) => self.hang = n,
            OverlayEdit::Panel(_, p) => self.panel = p,
            OverlayEdit::Priority(_, n) => self.priority = n,
            OverlayEdit::Intangible(_, on) => self.intangible = on,
            OverlayEdit::Place(_, p) => self.place = p,
            OverlayEdit::Delete(_) | OverlayEdit::RemoveIn(..) => {}
        }
    }
}

/// The fold hiding the line that starts at char offset `line_start`, as that
/// fold's own start offset — `None` when the line is drawn.
///
/// The single question folding asks, and both the renderer and `j` ask it, for
/// the same reason `expand_line` is shared: a line the frame does not draw and
/// a line the cursor may land on must be the same set, or point disappears.
///
/// Strictly *after* the fold's first line: `o.start < line_start` is false for
/// the line the fold begins on, which is what keeps a headline visible with its
/// body hidden underneath. And `< o.end` because the range is half-open, so the
/// line beginning exactly where a fold ends is outside it.
///
/// An overlay that [`Hide`]s its lines hides the first of them too, so for one of
/// those the answer is an offset that is not drawn either: only the caller that
/// puts point somewhere cares, and that is `clamp_cursor`.
///
/// Of a buffer this is [`Buffer::fold_over`](crate::Buffer::fold_over).
pub fn fold_hiding<'a>(
    overlays: impl IntoIterator<Item = &'a Overlay>,
    line_start: usize,
) -> Option<usize> {
    overlays
        .into_iter()
        .find(|o| {
            let first = o.start < line_start || (o.hide != Hide::No && o.start == line_start);
            (o.fold || o.hide != Hide::No) && first && line_start < o.end
        })
        .map(|o| o.start)
}

/// True when a fold *begins* inside `[start, end]` — the line that stays drawn
/// and gets the indicator. Inclusive at the end, so a fold anchored at the
/// newline still belongs to the line before it rather than to no line at all.
///
/// **A fold carrying an [`Overlay::image`] is not one of them**, and that is the
/// question this function exists to answer rather than an exception to it: the
/// marker means "there is more text here than you can see", and a typeset
/// fragment's hidden rows are the *source* of the picture drawn in their place.
/// The picture already says so, and better. Without this every line holding a
/// LaTeX preview grew an `…` on the end of it, inline `$x^2$` included — which
/// folds nothing at all and merely used the flag to claim its own rows.
pub fn fold_starts_in<'a>(
    overlays: impl IntoIterator<Item = &'a Overlay>,
    start: usize,
    end: usize,
) -> bool {
    overlays
        .into_iter()
        .any(|o| o.fold && o.image.is_none() && o.film.is_none() && (start..=end).contains(&o.start))
}

/// A change to an overlay, as it arrives from Lisp.
///
/// One [`EditorCommand`](crate::EditorCommand) variant carries all of these
/// rather than a dozen flat ones: they share a handle and a destination, and
/// none of them touches the document — an overlay is drawing, not text, which is
/// why `mutates_document` says no and a face can therefore be put on a
/// *generated* buffer like dired or magit.
///
/// One variant per attribute rather than one carrying a struct of options, for
/// the reason `overlay-put` has the shape it does: a config sets one thing at a
/// time and must not have to restate the other ten to do it. `None` clears.
#[derive(Clone, Debug, PartialEq)]
pub enum OverlayEdit {
    /// `None` clears the face.
    Face(OverlayId, Option<HlKind>),
    Background(OverlayId, Option<HlKind>),
    Display(OverlayId, Option<String>),
    Image(OverlayId, Option<ImageId>),
    /// Percent of the body size. `None`, and `Some(100)`, are body size.
    Scale(OverlayId, Option<u16>),
    /// `Some(false)` is upright *on purpose*, and outranks an earlier overlay's
    /// bold; `None` is no opinion. Same for [`OverlayEdit::Italic`].
    Bold(OverlayId, Option<bool>),
    Italic(OverlayId, Option<bool>),
    LineBackground(OverlayId, Option<HlKind>),
    LineRule(OverlayId, bool),
    LineBar(OverlayId, Option<HlKind>),
    LinePrefix(OverlayId, Option<String>),
    /// A mark in the gutter, which unlike [`OverlayEdit::LinePrefix`] leaves the
    /// text where it is.
    Gutter(OverlayId, Option<String>),
    /// That mark's own colour; `None` leaves it to the face.
    GutterFace(OverlayId, Option<HlKind>),
    /// What the pointer resting on this overlay says. See [`Overlay::help_echo`]
    /// — the one attribute here that changes no pixel until a mouse asks.
    HelpEcho(OverlayId, Option<String>),
    /// An SVG's path, drawn over the cells. See [`Overlay::icon`].
    Icon(OverlayId, Option<std::sync::Arc<str>>),
    /// Fold, or unfold, the lines after this overlay's first one.
    Fold(OverlayId, bool),
    /// Take the overlay's lines off the screen, its first one too.
    Hide(OverlayId, Hide),
    Underline(OverlayId, bool),
    Strike(OverlayId, bool),
    Wave(OverlayId, Option<HlKind>),
    Badge(OverlayId, Option<HlKind>),
    /// One thing about [`Overlay::cell`].
    Cell(OverlayId, crate::CellEdit),
    Align(OverlayId, Option<Align>),
    Hang(OverlayId, Option<u16>),
    Panel(OverlayId, Option<Panel>),
    Priority(OverlayId, i32),
    Intangible(OverlayId, Intangible),
    /// Where the overlay's image goes.
    Place(OverlayId, ImagePlace),
    Delete(OverlayId),
    /// Every overlay overlapping `[start, end)`, as Emacs' `remove-overlays`.
    RemoveIn(usize, usize),
}

impl OverlayEdit {
    /// The overlay this edit names; `None` for [`OverlayEdit::RemoveIn`], which
    /// names a range of the live buffer instead.
    pub fn id(&self) -> Option<OverlayId> {
        match *self {
            OverlayEdit::Face(id, _)
            | OverlayEdit::Background(id, _)
            | OverlayEdit::Display(id, _)
            | OverlayEdit::Image(id, _)
            | OverlayEdit::Scale(id, _)
            | OverlayEdit::Bold(id, _)
            | OverlayEdit::Italic(id, _)
            | OverlayEdit::LineBackground(id, _)
            | OverlayEdit::LineRule(id, _)
            | OverlayEdit::LineBar(id, _)
            | OverlayEdit::LinePrefix(id, _)
            | OverlayEdit::Gutter(id, _)
            | OverlayEdit::GutterFace(id, _)
            | OverlayEdit::HelpEcho(id, _)
            | OverlayEdit::Icon(id, _)
            | OverlayEdit::Fold(id, _)
            | OverlayEdit::Hide(id, _)
            | OverlayEdit::Underline(id, _)
            | OverlayEdit::Strike(id, _)
            | OverlayEdit::Wave(id, _)
            | OverlayEdit::Badge(id, _)
            | OverlayEdit::Cell(id, _)
            | OverlayEdit::Align(id, _)
            | OverlayEdit::Hang(id, _)
            | OverlayEdit::Panel(id, _)
            | OverlayEdit::Priority(id, _)
            | OverlayEdit::Intangible(id, _)
            | OverlayEdit::Place(id, _)
            | OverlayEdit::Delete(id) => Some(id),
            OverlayEdit::RemoveIn(..) => None,
        }
    }
}

/// How far behind the list [`Places`] may fall, as a multiple of the list: what
/// building it costs per overlay, over what looking at one overlay costs.
const BEHIND: usize = 8;

/// Where the overlays are, so that a question about one line is not a walk over
/// every overlay in the document.
///
/// A balanced tree laid over an array sorted by `start`: the middle entry is the
/// root and the halves either side of it are its subtrees. Sorting alone would
/// not do, because of the overlays that reach a long way. A fold over three
/// thousand lines starts far from most of the lines it hides, and "everything
/// that starts before this line" is half the file. So each entry also says how
/// far the furthest-reaching overlay under it goes, and a subtree that ends
/// before the question is never entered.
///
/// **It is allowed to be behind the list**, and that is what keeps a write as
/// cheap as it was. An overlay made since the tree was built is not in it: ids
/// only go up and the list is in the order they were made, so those are simply
/// the end of the list, and a question looks at them one by one. A deleted one is
/// still in it, under an id that finds nothing. Writing an attribute does not
/// concern it at all. Each question adds what it looked at for nothing to
/// `wasted`, and once that comes to the cost of building the tree the next
/// question builds it. So a pass making thousands of overlays with questions in
/// between builds it a few times rather than thousands, and a buffer that is only
/// being drawn soon has nothing left to waste.
#[derive(Default)]
struct Places {
    tree: Vec<Place>,
    /// The newest overlay in `tree`.
    newest: OverlayId,
    wasted: usize,
}

struct Place {
    start: usize,
    end: usize,
    /// The largest `end` in the subtree this entry is the root of.
    reach: usize,
    id: OverlayId,
}

impl Places {
    fn of(live: &[Overlay]) -> Self {
        /// Fills in `reach` below the middle of `tree`, and answers it.
        fn reach(tree: &mut [Place]) -> usize {
            let mid = tree.len() / 2;
            let (left, rest) = tree.split_at_mut(mid);
            let Some((root, right)) = rest.split_first_mut() else {
                return 0;
            };
            root.reach = root.end.max(reach(left)).max(reach(right));
            root.reach
        }
        let place = |o: &Overlay| Place { start: o.start, end: o.end, reach: 0, id: o.id };
        let mut tree: Vec<Place> = live.iter().map(place).collect();
        tree.sort_by_key(|p| p.start);
        reach(&mut tree);
        Self { tree, newest: live.last().map_or(0, |o| o.id), wasted: 0 }
    }

    /// The text moved, and `to` says where each position went. Every rule that
    /// moves positions keeps their order, so the tree stays sorted and the
    /// largest `end` of a subtree goes where that end does. What `to` cannot say
    /// is that an overlay is *gone*; those are deleted ones like any other.
    fn moved(&mut self, to: impl Fn(usize) -> usize) {
        for p in &mut self.tree {
            (p.start, p.end, p.reach) = (to(p.start), to(p.end), to(p.reach));
        }
    }

    /// The overlays in the tree touching `[start, end]`, oldest first, deleted
    /// ones and all.
    fn touching(&self, start: usize, end: usize) -> Vec<OverlayId> {
        fn walk(tree: &[Place], start: usize, end: usize, ids: &mut Vec<OverlayId>) {
            let mid = tree.len() / 2;
            let Some(root) = tree.get(mid).filter(|p| p.reach > start) else {
                return;
            };
            walk(&tree[..mid], start, end, ids);
            if root.start <= end {
                if root.end > start {
                    ids.push(root.id);
                }
                walk(&tree[mid + 1..], start, end, ids);
            }
        }
        let mut ids = Vec::new();
        walk(&self.tree, start, end, &mut ids);
        ids.sort_unstable();
        ids
    }
}

/// The overlays of one buffer, in char offsets, in the order they were made.
///
/// Asked about a place, it answers out of [`Places`], a sorted copy of the
/// positions that it keeps for itself: nobody outside has to know there is one.
///
/// ponytail: *deleting* them one at a time is quadratic, and this is the floor
/// rather than a slow implementation. The three modes that clear their own
/// overlays do it with `(mapc #'delete-overlay ovs)` over a list in creation
/// order, so every delete takes the front of the list and shifts every survivor
/// down — an [`Overlay`] is 184 bytes, so clearing 4000 of them moves 1.5 GB and
/// measures 41 ms against a 37 ms memory-bandwidth floor. No cheaper removal
/// exists for an order-preserving compacted array, and creation order is load
/// bearing: it is the order the renderer resolves attributes in. The two ways
/// out both cost more than they are worth today — batch the removals behind a
/// doomed set and compact once, which [`Overlays::all`] forbids because it hands
/// out a `&[Overlay]` that `crates/render` and `crates/app` read straight from
/// [`Buffer::overlays`](crate::Buffer::overlays); or keep a dead-prefix window
/// so a front delete is `head += 1`, which every method on this type then has to
/// know about. Worth it when a clear of a few thousand overlays stops being a
/// keypress you asked for and starts being something a mode does per keystroke.
#[derive(Default)]
pub struct Overlays {
    live: Vec<Overlay>,
    /// In a cell because it is brought up to date by the *questions*, which have
    /// only `&self`. The whole editor is behind one lock, so nobody else is here.
    places: RefCell<Places>,
    /// Whether an edit has let go of an [`ImageId`] since anyone last asked —
    /// by collapsing an overlay out of existence, by deleting one that named a
    /// bitmap, or by handing one a second bitmap over its first. The three are
    /// one flag because the only thing anybody does with the answer is sweep,
    /// and the sweep does not care which of them happened. See
    /// [`Overlays::take_dropped`].
    dropped: bool,
    /// Whether there has ever been a film here. The app asks for them every turn,
    /// and nearly every buffer can say no without a look at its overlays.
    films: bool,
}

impl Overlays {
    pub fn add(&mut self, id: OverlayId, start: usize, end: usize) {
        self.add_with(id, start, end, |_| {});
    }

    /// Where overlay `id` is in the list. A binary search, because creation
    /// order *is* id order: ids come from one counter that only goes up, and
    /// nothing here reorders. Org markup writes three or four attributes on each
    /// of thousands of overlays, and a scan per write made that quadratic.
    fn find(&self, id: OverlayId) -> Option<usize> {
        self.live.binary_search_by_key(&id, |o| o.id).ok()
    }

    /// [`Overlays::add`] with the payload filled in before it lands.
    ///
    /// For whoever has the whole payload at hand: a frozen terminal places
    /// thousands at once, one per coloured run of its scrollback, and says
    /// everything about each in one call rather than in one [`edit`] per
    /// attribute.
    ///
    /// [`edit`]: Overlays::edit
    pub fn add_with(
        &mut self,
        id: OverlayId,
        start: usize,
        end: usize,
        f: impl FnOnce(&mut Overlay),
    ) {
        debug_assert!(self.live.last().map_or(true, |o| o.id < id), "ids only go up");
        let mut o = Overlay::new(id, start, end);
        f(&mut o);
        self.live.push(o);
    }

    /// In creation order, which is the order the renderer resolves them in:
    /// **the most recently made overlay wins**, per attribute.
    pub fn all(&self) -> &[Overlay] {
        &self.live
    }

    pub fn has_films(&self) -> bool {
        self.films
    }

    /// Every film, with where in the text its overlay starts.
    pub fn films(&self) -> impl Iterator<Item = (usize, &Film)> {
        let any = if self.films { &self.live[..] } else { &[] };
        any.iter().filter_map(|o| Some((o.start, o.film.as_deref()?)))
    }

    pub fn films_mut(&mut self) -> impl Iterator<Item = (usize, &mut Film)> {
        let any = if self.films { &mut self.live[..] } else { &mut [] };
        any.iter_mut().filter_map(|o| Some((o.start, o.film.as_deref_mut()?)))
    }

    pub(crate) fn film_on(&self, id: OverlayId) -> Option<&Film> {
        self.live[self.find(id)?].film.as_deref()
    }

    pub(crate) fn film_on_mut(&mut self, id: OverlayId) -> Option<&mut Film> {
        let i = self.find(id)?;
        self.live[i].film.as_deref_mut()
    }

    /// The overlay film `id` is on.
    pub(crate) fn film_overlay(&self, id: u64) -> Option<OverlayId> {
        let any = if self.films { &self.live[..] } else { &[] };
        any.iter().find(|o| o.film.as_ref().is_some_and(|f| f.video.id == id)).map(|o| o.id)
    }

    /// Give overlay `id` a film, or say how the one it has is shown: `under` the
    /// text, or in its place, which folds the rest of `lines`.
    pub(crate) fn show_film(&mut self, id: OverlayId, film: Option<Film>, under: bool, lines: bool) {
        let Some(i) = self.find(id) else { return };
        let o = &mut self.live[i];
        if let Some(film) = film {
            self.films = true;
            o.film = Some(Box::new(film));
        }
        if let Some(f) = &mut o.film {
            f.under = under;
            o.fold = lines && !under;
            // Core counts a line's cells without its pictures, and a tag is long
            // enough to wrap. The renderer draws the film over this.
            o.display = (!under).then(String::new);
        }
    }

    pub(crate) fn drop_film(&mut self, id: u64) {
        for o in self.live.iter_mut().filter(|o| o.film.as_ref().is_some_and(|f| f.video.id == id)) {
            (o.film, o.fold, o.display) = (None, false, None);
        }
    }

    pub fn span(&self, id: OverlayId) -> Option<(usize, usize)> {
        self.find(id).map(|i| (self.live[i].start, self.live[i].end))
    }

    /// Everything touching `[start, end]`, in creation order, but for the ones with
    /// a [`priority`](Overlay::priority), which come after (or before) for it.
    ///
    /// `end` itself counts, which makes this the superset every question about a
    /// line can be answered from: given a line's text it includes what is anchored
    /// at the newline after it (a fold), and on an empty line, where `end` is
    /// `start`, what is on the line at all. Each question then has a rule of its
    /// own, [`on_line`](crate::display::on_line) or [`fold_hiding`], for the ends.
    pub fn touching(&self, start: usize, end: usize) -> Vec<&Overlay> {
        let mut places = self.places.borrow_mut();
        if places.wasted > BEHIND * self.live.len() {
            *places = Places::of(&self.live);
        }
        let ids = places.touching(start, end);
        let mut found: Vec<&Overlay> =
            ids.iter().filter_map(|&id| self.find(id)).map(|i| &self.live[i]).collect();
        let newer = self.live.iter().rev().take_while(|o| o.id > places.newest).count();
        places.wasted += newer + ids.len() - found.len();
        let newer = self.live[self.live.len() - newer..].iter();
        found.extend(newer.filter(|o| o.end > start && o.start <= end));
        // Stable, so equals stay in the order they were made in.
        if found.iter().any(|o| o.priority != 0) {
            found.sort_by_key(|o| o.priority);
        }
        found
    }

    /// Everything overlapping `[start, end)`, in creation order.
    pub fn in_range(&self, start: usize, end: usize) -> impl Iterator<Item = &Overlay> {
        self.touching(start, end).into_iter().filter(move |o| o.start < end)
    }

    /// Editing one this buffer does not have is silently nothing — the handle
    /// may name a deleted overlay. One another buffer owns never gets here:
    /// `Editor::apply` routes it to that buffer.
    ///
    /// Sets the [`take_dropped`] flag when the edit **let go of an
    /// [`ImageId`]**, which is the same question [`adjust`] and [`clamp`]
    /// answer and is answered here for the same reason: this is the only code
    /// that sees the overlay's `image` field on the way past, and the sweep it
    /// arms costs a walk over every buffer in the editor.
    ///
    /// Asked rather than assumed, in both directions:
    ///
    /// - a delete of an overlay carrying **no** image takes no name off any of
    ///   the roots [`Editor::prune_images`] walks, so the sweep would be a
    ///   guaranteed no-op. That is the common case by a mile — a mode clearing
    ///   its substitutions deletes thousands of overlays and almost none of
    ///   them is a preview — and arming the sweep on all of them is what made
    ///   `(mapc #'delete-overlay ovs)` drag a full editor walk behind every
    ///   iteration;
    /// - the *first* typeset — `image` going from `None` to `Some` —
    ///   displaces nothing, and sweeping there would free every bitmap
    ///   rasterised but not yet named. A page is built by adding its figures
    ///   and *then* setting the scene, so that window is real and the loss is
    ///   silent. `Image(_, Some(new))` over an overlay that already had one is
    ///   a different matter: it lets go of the first exactly as clearing it
    ///   would, and re-rendering the same fragment (a theme change, a zoom, an
    ///   edit inside `$…$`) is how that arm gets reached twice.
    ///
    /// [`take_dropped`]: Overlays::take_dropped
    /// [`adjust`]: Overlays::adjust
    /// [`clamp`]: Overlays::clamp
    /// [`Editor::prune_images`]: crate::Editor
    pub fn edit(&mut self, edit: OverlayEdit) {
        let id = match edit {
            OverlayEdit::Delete(id) => {
                if let Some(i) = self.find(id) {
                    self.dropped |= self.live.remove(i).image.is_some();
                }
                return;
            }
            OverlayEdit::RemoveIn(start, end) => {
                self.retain_freeing(|o| !(o.end > start && o.start < end));
                return;
            }
            _ => edit.id().expect("every other edit names one"),
        };
        let Some(i) = self.find(id) else {
            return;
        };
        let o = &mut self.live[i];
        // Had one, and is not being handed the same one back.
        let freed = matches!(edit, OverlayEdit::Image(_, i) if o.image.is_some() && o.image != i);
        o.put(edit);
        self.dropped |= freed;
    }

    /// [`Vec::retain`], arming the sweep if any overlay it threw away named a
    /// bitmap. One pass rather than a lookup and then a `retain`: the predicate
    /// is already visiting the overlay whose `image` is the answer.
    fn retain_freeing(&mut self, keep: impl Fn(&Overlay) -> bool) {
        let mut freed = false;
        self.live.retain(|o| {
            if keep(o) {
                return true;
            }
            freed |= o.image.is_some();
            false
        });
        self.dropped |= freed;
    }

    /// Arms `dropped` like every other route that lets an overlay go, which is
    /// the whole point of it being here and not an inlined `live.clear()`.
    ///
    /// `Buffer::adopt` calls this — a revert, an auto-revert, a buffer taking
    /// the text of the file underneath it — and a document being reverted is
    /// exactly the one whose previews were rasterised a moment ago. Without the
    /// flag those bitmaps had no name left in any of the three roots and no
    /// sweep to notice, so they stayed until something unrelated dropped an
    /// overlay somewhere else.
    pub fn clear(&mut self) {
        self.dropped |= self.live.iter().any(|o| o.image.is_some());
        self.live.clear();
        *self.places.get_mut() = Places::default();
    }

    /// Every [`ImageId`] still referenced. The buffer prunes its bitmaps against
    /// this, so deleting the last overlay on an image frees it.
    pub fn images(&self) -> impl Iterator<Item = ImageId> + '_ {
        self.live.iter().filter_map(|o| o.image)
    }

    /// `[start, start + removed)` has just become `inserted` characters.
    ///
    /// Both ends move by the marker rule, with Emacs' default insertion types:
    /// the start `Stay`s, so text typed at the front lands *inside*, and the end
    /// `Stay`s too, so text typed at the back lands *outside*. What the cursor
    /// cannot go into, text cannot be typed into: an [`Intangible`] one moves along
    /// instead, or the first letter in an empty cell of a table would be hidden with
    /// the padding behind it. ponytail: those are fixed rather than the `front-advance` / `rear-advance` pair
    /// `make-overlay` takes in Emacs. Nothing has wanted the other three
    /// combinations; adding them is two booleans on [`Overlay`] and two
    /// arguments on the primitive.
    ///
    /// Answers whether an overlay went, because the caller's real question is
    /// "could this edit have orphaned a bitmap" and this is the only place that
    /// knows.
    pub fn adjust(&mut self, start: usize, removed: usize, inserted: usize) -> bool {
        let to = |at| adjust_pos(at, Insertion::Stay, start, removed, inserted);
        self.places.get_mut().moved(to);
        let mut pushed = false;
        for o in &mut self.live {
            if removed == 0 && o.start == start && o.intangible != Intangible::No {
                (o.start, o.end) = (start + inserted, to(o.end));
                pushed = true;
                continue;
            }
            // Swallowed by a deletion that began in front of it and ended at its
            // end. The marker rule alone collapses the start onto the edit but
            // carries an end sitting on the deletion's end past everything
            // inserted, so the overlay comes back stretched over text it never
            // saw: show-paren's lit `}` at the end of a notebook's JSON came
            // back as one `keyword` face over every cell. Only the exact
            // replacement of its own range keeps it (the test below says why).
            if start < o.start && o.end <= start + removed {
                (o.start, o.end) = (start, start);
                continue;
            }
            (o.start, o.end) = (to(o.start), to(o.end));
        }
        if pushed {
            // Where the tree has them is where they were.
            *self.places.get_mut() = Places::default();
        }
        self.drop_collapsed()
    }

    /// Pull every overlay back inside a document that was replaced under them —
    /// undo restores a whole snapshot, so positions are all that survive. Same
    /// answer as [`Overlays::adjust`], for the same reason.
    pub fn clamp(&mut self, len: usize) -> bool {
        self.places.get_mut().moved(|at| at.min(len));
        for o in &mut self.live {
            o.start = o.start.min(len);
            o.end = o.end.min(len);
        }
        self.drop_collapsed()
    }

    /// Throw away the overlays whose two ends have just met, and say whether
    /// there were any.
    ///
    /// An edit that swallowed the whole range collapses both ends onto its own
    /// start. Emacs would keep the empty overlay; we drop it, because every
    /// payload here is *about* the text underneath — a `display` string over no
    /// text would still be drawn, which is a ghost nobody asked for.
    ///
    /// The *answer* is worth returning because one of those payloads is an
    /// image, and the overlay that just went may have been the last thing
    /// naming a few hundred KB of rasterised LaTeX. Sweeping for that costs a
    /// walk over every buffer, so it must happen when an overlay actually went
    /// and not on every keystroke.
    fn drop_collapsed(&mut self) -> bool {
        let before = self.live.len();
        self.live.retain(|o| o.start < o.end);
        let dropped = self.live.len() < before;
        self.dropped |= dropped;
        dropped
    }

    /// Has an edit dropped an overlay since this was last asked?
    ///
    /// The flag exists because the two ends of the question are five frames
    /// apart: the drop happens in `Buffer::splice`, and the bitmaps belong to
    /// the `Editor` above it, so the answer cannot simply be returned up a
    /// stack of private edit methods that all return `()`. It waits here.
    ///
    /// *Taken* rather than read, so a sweep that has already happened does not
    /// happen again on the next edit. Being taken late is harmless — a sweep
    /// walks every buffer, so it frees exactly the same bitmaps whenever it
    /// runs — which is what makes leaving the flag on a parked buffer safe.
    pub fn take_dropped(&mut self) -> bool {
        std::mem::take(&mut self.dropped)
    }
}

impl crate::Buffer {
    /// The overlays on the line whose text is `[start, end)`, and on the newline
    /// that ends it, in creation order. **The way to ask about a line**:
    /// [`Buffer::overlays`] is every overlay there is, and a frame asks about each
    /// line it draws, so walking that list made drawing a long org file slower
    /// with every heading in it.
    ///
    /// What comes back is what [`fold_hiding`], [`fold_starts_in`],
    /// [`line_style`](crate::rows::line_style) and
    /// [`display_subs`](crate::display::display_subs) want to be given. Offsets
    /// rather than a line number because every one of those wants the same two, and
    /// finding them in the rope is what a line without overlays costs.
    ///
    /// [`Buffer::overlays`]: crate::Buffer::overlays
    pub fn overlays_on(&self, start: usize, end: usize) -> Vec<&Overlay> {
        self.overlays.touching(start, end)
    }

    /// The start of the fold hiding buffer line `line`; `None` when it is drawn.
    pub fn fold_over(&self, line: usize) -> Option<usize> {
        let start = self.line_start(line);
        fold_hiding(self.overlays_on(start, start), start)
    }

    /// Whether `line` is hidden as a part of the drawn line above it.
    pub(crate) fn hidden_with_above(&self, line: usize) -> bool {
        let start = self.line_start(line);
        self.overlays_on(start, start)
            .into_iter()
            .any(|o| o.hide == Hide::WithAbove && o.start <= start && start < o.end)
    }

    /// Where the text that is not there to the cursor starts and ends, if the
    /// character at `pos` is in any.
    pub(crate) fn intangible_at(&self, pos: usize) -> Option<(usize, usize)> {
        self.markup_at(pos, Intangible::Yes)
    }

    /// The same of the [`Atom`](Intangible::Atom) at `pos`.
    pub(crate) fn atom_at(&self, pos: usize) -> Option<(usize, usize)> {
        self.markup_at(pos, Intangible::Atom)
    }

    fn markup_at(&self, pos: usize, kind: Intangible) -> Option<(usize, usize)> {
        let over = self.overlays.touching(pos, pos).into_iter();
        over.filter(|o| o.intangible == kind && o.start <= pos && pos < o.end).map(|o| (o.start, o.end)).max_by_key(|r| r.1)
    }

    /// Whether one [`Intangible::Yes`] ends at `pos` and another starts there.
    pub(crate) fn between_intangibles(&self, pos: usize) -> bool {
        let over = self.overlays.touching(pos.saturating_sub(1), pos + 1);
        let with = |f: &dyn Fn(&Overlay) -> bool| over.iter().any(|o| o.intangible == Intangible::Yes && f(o));
        with(&|o| o.end == pos && o.start < pos) && with(&|o| o.start == pos && o.end > pos)
    }

    /// Whether an overlay hides `line`, rather than a fold.
    pub(crate) fn line_hidden(&self, line: usize) -> bool {
        let start = self.line_start(line);
        self.overlays_on(start, start)
            .into_iter()
            .any(|o| o.hide != Hide::No && o.start <= start && start < o.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One overlay over `[start, end)`, so an invariant reads as a before/after.
    fn overlay(start: usize, end: usize) -> Overlays {
        let mut o = Overlays::default();
        o.add(1, start, end);
        o
    }

    /// Where `[5, 10)` ends up after the edit `(start, removed, inserted)`.
    fn after(edit: (usize, usize, usize)) -> Option<(usize, usize)> {
        let mut o = overlay(5, 10);
        o.adjust(edit.0, edit.1, edit.2);
        o.span(1)
    }

    #[test]
    fn an_edit_entirely_before_an_overlay_slides_it() {
        assert_eq!(after((0, 0, 3)), Some((8, 13)));
        assert_eq!(after((0, 3, 0)), Some((2, 7)));
        // ...including a deletion ending exactly where it starts.
        assert_eq!(after((2, 3, 0)), Some((2, 7)));
    }

    #[test]
    fn an_edit_entirely_after_an_overlay_leaves_it_alone() {
        assert_eq!(after((10, 0, 4)), Some((5, 10)));
        assert_eq!(after((12, 5, 0)), Some((5, 10)));
    }

    /// Emacs' default insertion types, and the whole reason an overlay is a
    /// marker *pair*: the two ends answer an insertion at the boundary
    /// differently.
    #[test]
    fn text_typed_at_the_front_lands_inside_and_at_the_back_outside() {
        assert_eq!(after((5, 0, 2)), Some((5, 12)));
        assert_eq!(after((10, 0, 2)), Some((5, 10)));
    }

    #[test]
    fn an_edit_inside_an_overlay_resizes_it() {
        assert_eq!(after((7, 0, 3)), Some((5, 13)));
        assert_eq!(after((7, 2, 0)), Some((5, 8)));
        assert_eq!(after((7, 2, 5)), Some((5, 13)));
    }

    /// The cases the marker machinery exists for: an edit that straddles one
    /// end, or contains the whole thing.
    #[test]
    fn a_deletion_straddling_an_end_clips_the_overlay_to_what_survived() {
        // over the tail
        assert_eq!(after((8, 5, 0)), Some((5, 8)));
        // over the head
        assert_eq!(after((3, 4, 0)), Some((3, 6)));
        // over the head, replaced by more text than it removed
        assert_eq!(after((3, 4, 6)), Some((3, 12)));
    }

    #[test]
    fn an_overlay_whose_text_is_deleted_is_deleted_with_it() {
        assert_eq!(after((5, 5, 0)), None);
        assert_eq!(after((0, 20, 0)), None);
        // ...but a replacement of exactly the range keeps it, over the new text:
        // there is still something for the payload to be about.
        assert_eq!(after((5, 5, 3)), Some((5, 8)));
        // A replacement reaching in front of it is not that: what was inserted
        // replaced more than its text, and covering all of it is a lie.
        assert_eq!(after((3, 7, 20)), None);
    }

    #[test]
    fn clamping_pulls_an_overlay_into_a_document_that_shrank() {
        let mut o = overlay(5, 10);
        o.clamp(7);
        assert_eq!(o.span(1), Some((5, 7)));
        o.clamp(3);
        assert_eq!(o.span(1), None, "nothing left for it to be about");
    }

    /// The signal the image sweep hangs off. It has to be *exact* in both
    /// directions: a false "yes" is a walk over every buffer on a keystroke,
    /// and a false "no" is a bitmap that is never freed.
    #[test]
    fn an_edit_says_whether_it_dropped_an_overlay() {
        let dropped = |edit: (usize, usize, usize)| overlay(5, 10).adjust(edit.0, edit.1, edit.2);
        assert!(!dropped((0, 0, 3)), "an edit before it only slid it");
        assert!(!dropped((8, 5, 0)), "and one over the tail only clipped it");
        assert!(dropped((0, 20, 0)), "this one swallowed it whole");

        let mut o = overlay(5, 10);
        assert!(o.adjust(0, 20, 0));
        assert!(!o.adjust(0, 20, 0), "and there is nothing left to drop twice");

        let mut o = overlay(5, 10);
        assert!(!o.clamp(7));
        assert!(o.clamp(3));

        // Taken, not read: the sweep the first answer bought must not be paid
        // for again on the next edit.
        let mut o = overlay(5, 10);
        assert!(!o.take_dropped(), "nothing has happened yet");
        o.adjust(0, 0, 3);
        assert!(!o.take_dropped(), "and an edit that dropped nothing is nothing");
        o.adjust(0, 20, 0);
        assert!(o.take_dropped());
        assert!(!o.take_dropped(), "asked twice, answered once");
    }

    #[test]
    fn in_range_is_overlap_rather_than_containment() {
        let mut o = Overlays::default();
        o.add(1, 0, 5);
        o.add(2, 5, 10);
        o.add(3, 10, 15);
        let ids = |a, b| o.in_range(a, b).map(|o| o.id).collect::<Vec<_>>();
        assert_eq!(ids(4, 11), vec![1, 2, 3]);
        // Touching at a boundary is not overlapping, at either end.
        assert_eq!(ids(5, 10), vec![2]);
        assert_eq!(ids(0, 0), Vec::<OverlayId>::new());
    }

    #[test]
    fn properties_are_set_and_cleared_by_handle() {
        let mut o = overlay(5, 10);
        o.edit(OverlayEdit::Face(1, Some(HlKind::Keyword)));
        o.edit(OverlayEdit::Display(1, Some("◉".into())));
        assert_eq!(o.all()[0].face, Some(HlKind::Keyword));
        assert_eq!(o.all()[0].display.as_deref(), Some("◉"));
        o.edit(OverlayEdit::Display(1, None));
        assert_eq!(o.all()[0].display, None);
        // A handle no overlay has is silently nothing, never a panic: it came
        // from arithmetic in Lisp and can be anything.
        o.edit(OverlayEdit::Face(99, Some(HlKind::String)));
        o.edit(OverlayEdit::Delete(99));
        assert_eq!(o.all().len(), 1);
        o.edit(OverlayEdit::Delete(1));
        assert!(o.all().is_empty());
    }

    /// The attributes that arrived with typesetting. Tri-state throughout, and
    /// that is the part worth a test: `Some(false)` is a claim ("upright") and
    /// `None` is the absence of one, which is what lets a later overlay take an
    /// earlier one's bold off without also clearing its size.
    #[test]
    fn rich_display_attributes_are_set_and_cleared_by_handle() {
        let mut o = overlay(5, 10);
        o.edit(OverlayEdit::Scale(1, Some(150)));
        o.edit(OverlayEdit::Bold(1, Some(true)));
        o.edit(OverlayEdit::Italic(1, Some(false)));
        o.edit(OverlayEdit::LineBackground(1, Some(HlKind::Code)));
        o.edit(OverlayEdit::LinePrefix(1, Some("▎ ".into())));
        let at = |o: &Overlays| {
            let o = &o.all()[0];
            (o.scale, o.bold, o.italic, o.line_background, o.line_prefix.clone())
        };
        assert_eq!(
            at(&o),
            (Some(150), Some(true), Some(false), Some(HlKind::Code), Some("▎ ".into()))
        );
        // Body size is not a scale, however it is spelled: the renderer asks
        // "is this line bigger than the text", and 100% is not.
        o.edit(OverlayEdit::Scale(1, Some(100)));
        assert_eq!(at(&o).0, None);
        // Clearing one leaves the rest, which is the whole of "per attribute".
        o.edit(OverlayEdit::Bold(1, None));
        assert_eq!(at(&o).1, None);
        assert_eq!(at(&o).3, Some(HlKind::Code));
        o.edit(OverlayEdit::LinePrefix(1, None));
        assert_eq!(at(&o).4, None);
        // A handle no overlay has stays silent here too — these arrive from the
        // same arithmetic in Lisp as every other edit.
        o.edit(OverlayEdit::Scale(99, Some(200)));
        assert_eq!(o.all().len(), 1);
    }

    /// Folding, as the one predicate the renderer and `j` both ask. "abc\ndef\n
    /// ghi\njkl" has line starts 0, 4, 8, 12; a fold over `[2, 11)` begins on
    /// line 0 and reaches into line 2.
    #[test]
    fn a_fold_hides_the_lines_after_its_own() {
        let mut o = overlay(2, 11);
        o.edit(OverlayEdit::Fold(1, true));
        let all = o.all();
        // The line the fold *starts* on is still drawn — it is the headline,
        // and hiding it would hide the thing you fold from.
        assert_eq!(fold_hiding(all, 0), None);
        assert_eq!(fold_hiding(all, 4), Some(2));
        assert_eq!(fold_hiding(all, 8), Some(2));
        // Half-open: the line beginning exactly where the fold ends is outside.
        assert_eq!(fold_hiding(all, 11), None);
        assert_eq!(fold_hiding(all, 12), None);
        // ...and the indicator goes on the line the fold begins on, found by
        // asking with that line's own range.
        assert!(fold_starts_in(all, 0, 3));
        assert!(!fold_starts_in(all, 4, 7));

        // An ordinary overlay is not a fold, however much of the buffer it
        // covers: `fold` is a claim, not a consequence of having a range.
        let mut plain = overlay(2, 11);
        plain.edit(OverlayEdit::Display(1, Some("x".into())));
        assert_eq!(fold_hiding(plain.all(), 4), None);
        // ...and unfolding is the same edit the other way, so one overlay can
        // be cycled without being remade.
        o.edit(OverlayEdit::Fold(1, false));
        assert_eq!(fold_hiding(o.all(), 4), None);
    }

    /// A typeset fragment hides its own source and must not also announce it.
    ///
    /// `org-latex-preview` folds a `\begin{align}` so the blank rows its source
    /// became stop existing — otherwise the equation sits at the top of a hole
    /// as deep as the source was long. Those rows are still hidden, so
    /// `fold_hiding` has to keep saying so or `j` would step onto a row nobody
    /// draws; what they are *not* is text you are being kept from, and an `…` on
    /// the end of the line claims they are.
    #[test]
    fn a_fold_carrying_an_image_gets_no_marker() {
        let mut o = overlay(2, 11);
        o.edit(OverlayEdit::Fold(1, true));
        o.edit(OverlayEdit::Image(1, Some(7)));
        let all = o.all();
        // Still a fold in every way that moves the cursor or counts a row...
        assert_eq!(fold_hiding(all, 4), Some(2));
        // ...and not one for the purpose of drawing the indicator.
        assert!(!fold_starts_in(all, 0, 3));

        // Taking the image off puts the marker back, so this is a property of
        // the overlay rather than of how it was made.
        o.edit(OverlayEdit::Image(1, None));
        assert!(fold_starts_in(o.all(), 0, 3));
    }

    /// A fold is a marker pair like every other overlay, so it *moves* — and a
    /// fold that stopped covering the text it was folding would hide the wrong
    /// lines, which is worse than not folding at all.
    #[test]
    fn a_fold_follows_the_text_it_hides() {
        let mut o = overlay(2, 11);
        o.edit(OverlayEdit::Fold(1, true));
        o.adjust(0, 0, 4); // four characters typed above it
        assert_eq!(o.span(1), Some((6, 15)));
        assert_eq!(fold_hiding(o.all(), 8), Some(6));
        // Delete everything it covered and the fold goes with it, so nothing is
        // left hiding lines that are no longer there.
        o.adjust(6, 9, 0);
        assert_eq!(fold_hiding(o.all(), 8), None);
    }

    #[test]
    fn remove_in_takes_everything_that_overlaps() {
        let mut o = Overlays::default();
        o.add(1, 0, 5);
        o.add(2, 5, 10);
        o.add(3, 10, 15);
        o.edit(OverlayEdit::RemoveIn(4, 6));
        assert_eq!(o.all().iter().map(|o| o.id).collect::<Vec<_>>(), vec![3]);
    }

    // --- asking about a place ----------------------------------------------

    /// Numbers that are the same on every run (xorshift), so a failure can be
    /// run again.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n.max(1) as u64) as usize
        }
    }

    /// The tree is a second copy of what the list says, so the list is the test:
    /// whatever was made, deleted or typed, and however far behind the tree is,
    /// a question answers what looking at every overlay would have.
    #[test]
    fn asking_about_a_place_answers_what_a_walk_of_the_whole_list_would() {
        let mut dice = Dice(0x5EED);
        let (mut built, mut answers) = (0, 0);
        for round in 0..60 {
            let (mut o, mut len, mut id) = (Overlays::default(), 2_000usize, 0);
            for _ in 0..400 {
                let at = dice.below(len + 1);
                match dice.below(20) {
                    // Most cover a word; one in ten reaches across the document.
                    0..=9 => {
                        let long = if dice.below(10) == 0 { len } else { 12 };
                        let end = (at + 1 + dice.below(long)).min(len);
                        if at < end {
                            id += 1;
                            o.add(id, at, end);
                            o.edit(OverlayEdit::Fold(id, dice.below(3) == 0));
                        }
                    }
                    10 | 11 => o.edit(OverlayEdit::Delete(dice.below(id as usize + 1) as u64)),
                    12 => o.edit(OverlayEdit::RemoveIn(at, at + dice.below(30))),
                    13 if dice.below(40) == 0 => {
                        len = len / 2 + 1;
                        o.clamp(len);
                    }
                    14 if dice.below(80) == 0 => o.clear(),
                    // Text typed, deleted, or replaced.
                    _ => {
                        let removed = dice.below(3) * dice.below(20).min(len - at);
                        let removed = removed.min(len - at);
                        let inserted = dice.below(3) * dice.below(10);
                        o.adjust(at, removed, inserted);
                        len = len - removed + inserted;
                    }
                }
                // Rounds differ in how often they ask, which is what decides
                // whether the tree is fresh, stale or not there yet.
                for _ in 0..dice.below(round % 12 + 1) {
                    let (a, n) = (dice.below(len + 2), dice.below(60));
                    let b = a + if dice.below(3) == 0 { 0 } else { n };
                    let slow: Vec<&Overlay> =
                        o.all().iter().filter(|o| o.end > a && o.start <= b).collect();
                    assert_eq!(o.touching(a, b), slow, "round {round}, [{a}, {b}]");
                    let slow: Vec<&Overlay> =
                        o.all().iter().filter(|o| o.end > a && o.start < b).collect();
                    assert_eq!(o.in_range(a, b).collect::<Vec<_>>(), slow, "[{a}, {b})");
                    assert_eq!(fold_hiding(o.touching(a, a), a), fold_hiding(o.all(), a));
                    answers += slow.len();
                }
                built += usize::from(!o.places.borrow().tree.is_empty());
            }
        }
        assert!(answers > 10_000 && built > 1_000, "nothing was tested: {answers}, {built}");
    }

    /// The same promise a line at a time, for everything a line is asked: what
    /// [`crate::Buffer::overlays_on`] leaves out must not have mattered.
    #[test]
    fn a_line_asked_for_its_own_overlays_reads_as_it_did_from_all_of_them() {
        use crate::display::{display_subs, on_line};
        use crate::rows::line_style;
        let mut dice = Dice(0xB0B);
        let mut buf = crate::Buffer::from_str(&"* head\n\nsome text\n  - item\n".repeat(40));
        for id in 1..600 {
            let at = dice.below(buf.len_chars());
            let long = [1, 3, 15, 200][dice.below(4)];
            buf.overlays.add_with(id, at, (at + long).min(buf.len_chars()), |o| {
                o.fold = dice.below(8) == 0;
                o.scale = (dice.below(4) == 0).then_some(150);
                o.line_prefix = (dice.below(4) == 0).then(|| format!("{id}"));
                o.gutter = (dice.below(4) == 0).then(|| format!("{id}"));
                o.display = (dice.below(4) == 0).then(|| format!("{id}"));
                o.image = (dice.below(6) == 0).then_some(1);
            });
            let at = dice.below(buf.len_chars());
            buf.delete_range(at, (at + dice.below(4)).min(buf.len_chars()));
            buf.insert_at(at, ["", "x", "\n", "a\nb"][dice.below(4)]);
            let l = dice.below(buf.len_lines());
            let start = buf.line_start(l);
            let end = start + buf.line_len(l);
            let (on, all) = (buf.overlays_on(start, end), buf.overlays());
            let on = || on.iter().copied();
            assert_eq!(buf.fold_over(l), fold_hiding(all, start), "line {l}");
            assert_eq!(fold_starts_in(on(), start, end), fold_starts_in(all, start, end));
            assert_eq!(line_style(on(), start, end), line_style(all, start, end));
            assert_eq!(display_subs(on(), start, end), display_subs(all, start, end));
            let rule = |o: &&Overlay| on_line(o, start, end);
            assert!(on().filter(rule).eq(all.iter().filter(rule)), "line {l}");
        }
    }

    /// What the tree costs to keep, in the two uses it is for: an org file being
    /// marked up with questions in between, and a page that is only being drawn.
    #[test]
    fn the_tree_is_built_seldom_and_then_nothing_is_looked_at_twice() {
        let mut o = Overlays::default();
        let (mut builds, mut newest) = (0, 0);
        for id in 1..=5_000 {
            o.add(id, id as usize * 10, id as usize * 10 + 5);
            o.touching(id as usize * 10, id as usize * 10 + 9);
            let now = o.places.borrow().newest;
            builds += usize::from(now != newest);
            newest = now;
        }
        assert!(builds < 60, "built {builds} times over 5000 overlays");

        // Drawing alone brings it up to date, and from then on every overlay
        // looked at is one that is on the line.
        let frame = || {
            for at in 1..200 {
                assert_eq!(o.touching(at * 100, at * 100 + 1).len(), 1);
            }
            o.places.borrow().wasted
        };
        assert!((0..50).any(|_| frame() == 0));
        assert_eq!(frame(), 0);
        // Typing moves it rather than losing it.
        o.adjust(0, 0, 1);
        assert_eq!(o.touching(101, 102).len(), 1);
        assert_eq!(o.places.borrow().wasted, 0);
    }
}

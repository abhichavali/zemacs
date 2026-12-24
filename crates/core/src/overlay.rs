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

use crate::marker::{adjust_pos, Insertion};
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
            line_prefix: None,
            gutter: None,
            help_echo: None,
            fold: false,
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
pub fn fold_hiding(overlays: &[Overlay], line_start: usize) -> Option<usize> {
    overlays
        .iter()
        .find(|o| o.fold && o.start < line_start && line_start < o.end)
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
pub fn fold_starts_in(overlays: &[Overlay], start: usize, end: usize) -> bool {
    overlays
        .iter()
        .any(|o| o.fold && o.image.is_none() && (start..=end).contains(&o.start))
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
    LinePrefix(OverlayId, Option<String>),
    /// A mark in the gutter, which unlike [`OverlayEdit::LinePrefix`] leaves the
    /// text where it is.
    Gutter(OverlayId, Option<String>),
    /// What the pointer resting on this overlay says. See [`Overlay::help_echo`]
    /// — the one attribute here that changes no pixel until a mouse asks.
    HelpEcho(OverlayId, Option<String>),
    /// Fold, or unfold, the lines after this overlay's first one.
    Fold(OverlayId, bool),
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
            | OverlayEdit::LinePrefix(id, _)
            | OverlayEdit::Gutter(id, _)
            | OverlayEdit::HelpEcho(id, _)
            | OverlayEdit::Fold(id, _)
            | OverlayEdit::Delete(id) => Some(id),
            OverlayEdit::RemoveIn(..) => None,
        }
    }
}

/// The overlays of one buffer, in char offsets, in the order they were made.
///
/// ponytail: a `Vec` scanned linearly, for the same reason [`crate::marker`] is
/// one — a handful per buffer, placed by a command. That stops being true the
/// day something puts one on every hit of a search (avy will), and the answer
/// then is the same: an interval tree, or at least keeping the list sorted by
/// `start` so the renderer can binary-search a line.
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
    /// Whether an edit has let go of an [`ImageId`] since anyone last asked —
    /// by collapsing an overlay out of existence, by deleting one that named a
    /// bitmap, or by handing one a second bitmap over its first. The three are
    /// one flag because the only thing anybody does with the answer is sweep,
    /// and the sweep does not care which of them happened. See
    /// [`Overlays::take_dropped`].
    dropped: bool,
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
    /// The bulk path, and it exists for a cost rather than for taste: [`edit`]
    /// finds its overlay by scanning the list, which is nothing for the handful
    /// a config places by hand and quadratic for the thousands a frozen terminal
    /// places at once — one per coloured run of its scrollback, four attributes
    /// each. Same overlay, same list, no scan.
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

    pub fn span(&self, id: OverlayId) -> Option<(usize, usize)> {
        self.find(id).map(|i| (self.live[i].start, self.live[i].end))
    }

    /// Everything overlapping `[start, end)`, in creation order.
    pub fn in_range(&self, start: usize, end: usize) -> impl Iterator<Item = &Overlay> {
        self.live
            .iter()
            .filter(move |o| o.end > start && o.start < end)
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
        // Set after the borrow of `o` ends, which is the only reason it is a
        // local rather than a write straight to the field.
        let mut freed = false;
        match edit {
            OverlayEdit::Face(_, k) => o.face = k,
            OverlayEdit::Background(_, k) => o.background = k,
            OverlayEdit::Display(_, s) => o.display = s,
            OverlayEdit::Image(_, i) => {
                // Had one, and is not being handed the same one back.
                freed = o.image.is_some() && o.image != i;
                o.image = i;
            }
            // 100% is the body size, which is what "no scale" already means —
            // folded here so the renderer never has to ask the question twice.
            OverlayEdit::Scale(_, s) => o.scale = s.filter(|&s| s != 100),
            OverlayEdit::Bold(_, b) => o.bold = b,
            OverlayEdit::Italic(_, i) => o.italic = i,
            OverlayEdit::LineBackground(_, k) => o.line_background = k,
            OverlayEdit::LinePrefix(_, s) => o.line_prefix = s,
            OverlayEdit::Gutter(_, s) => o.gutter = s,
            OverlayEdit::HelpEcho(_, s) => o.help_echo = s,
            OverlayEdit::Fold(_, f) => o.fold = f,
            OverlayEdit::Delete(_) | OverlayEdit::RemoveIn(..) => unreachable!("returned above"),
        }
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
    /// `Stay`s too, so text typed at the back lands *outside*. ponytail: those
    /// are fixed rather than the `front-advance` / `rear-advance` pair
    /// `make-overlay` takes in Emacs. Nothing has wanted the other three
    /// combinations; adding them is two booleans on [`Overlay`] and two
    /// arguments on the primitive.
    ///
    /// Answers whether an overlay went, because the caller's real question is
    /// "could this edit have orphaned a bitmap" and this is the only place that
    /// knows.
    pub fn adjust(&mut self, start: usize, removed: usize, inserted: usize) -> bool {
        for o in &mut self.live {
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
            o.start = adjust_pos(o.start, Insertion::Stay, start, removed, inserted);
            o.end = adjust_pos(o.end, Insertion::Stay, start, removed, inserted);
        }
        self.drop_collapsed()
    }

    /// Pull every overlay back inside a document that was replaced under them —
    /// undo restores a whole snapshot, so positions are all that survive. Same
    /// answer as [`Overlays::adjust`], for the same reason.
    pub fn clamp(&mut self, len: usize) -> bool {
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
}

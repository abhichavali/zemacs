//! Fonts and faces: the candidate lists and the search behind them, opening a
//! face, the bounded face cache, and which face a cut — or one character the
//! chosen face has no glyph for — is set in.

use super::*;

/// The coding face that ships with the editor, in `runtime/fonts/` with its
/// licence: its regular, bold, italic and bold italic, each drawn as such.
///
/// Shipped because the alternative is whatever the machine has. On a Mac with no
/// coding font installed that was SF Mono, opened by its file and so at the
/// file's default weight, which is Light: the whole editor was thin, every bold
/// in it was a smear of the thin one, and it looked like nobody's choice.
const SHIPPED_FONT: &str = "JetBrainsMono-Regular.ttf";

/// And the one the editor's own words are set in: Inter, which was drawn for
/// labels and menus on a screen. The Mac's own San Francisco is there on every
/// Mac, but the weights its file names are all cut for headings, and too tight
/// at the size of a tab.
const SHIPPED_UI_FONT: &str = "Inter-Regular.ttf";

/// The runtime directory's fonts. Read where [`SHIPPED_FONT`] is looked for and
/// where the picker lists what there is.
pub(crate) fn shipped_fonts() -> PathBuf {
    runtime_dir().join("fonts")
}

pub(crate) fn runtime_dir() -> PathBuf {
    std::env::var_os("ZEMACS_RUNTIME")
        .map_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../runtime")), PathBuf::from)
}

/// Monospace faces to try when the shipped one is not there, in order. Earlier
/// entries win.
///
/// The order is by how much of a buffer each can set: SF Mono and Menlo have the
/// arrows, bullets and mathematics that org and magit draw with, and Monaco has
/// fewer and no bold.
pub(crate) const FONT_CANDIDATES: &[&str] = &[
    "/System/Library/Fonts/SFNSMono.ttf",
    "/System/Library/Fonts/Menlo.ttc",
    "/System/Library/Fonts/Monaco.ttf",
    "/System/Library/Fonts/Supplemental/Andale Mono.ttf",
    "/System/Library/Fonts/Supplemental/Courier New.ttf",
    "/Library/Fonts/Andale Mono.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
];

/// Proportional faces to try, in order, for the prose of a *scene*. Earlier
/// entries win. Nothing on the cell grid is ever set in one of these.
///
/// The order is reading-driven where the list above is coverage-driven: these
/// are all text faces rather than display ones, and the first three are the
/// ones designed for a paragraph at a screen's resolution. Charter is first
/// because it was drawn for exactly this — a serif that holds up at low
/// rendering resolutions — and because it ships with every macOS. New York is
/// Apple's own reading serif and is next for coverage: it is the one here most
/// likely to have the arrows and set symbols a mathematics document is full of.
/// The Windows-heritage faces at the end are there because a machine that has
/// none of the Apple ones has usually got those.
///
/// A serif rather than a sans throughout, and that is a taste decision written
/// down rather than defended: the thing this subsystem is for is a *printed
/// page*, and the page it is being built against is a mathematics text.
pub(crate) const PROSE_CANDIDATES: &[&str] = &[
    "/System/Library/Fonts/Supplemental/Charter.ttc",
    "/System/Library/Fonts/NewYork.ttf",
    "/System/Library/Fonts/Palatino.ttc",
    "/System/Library/Fonts/Supplemental/Georgia.ttf",
    "/System/Library/Fonts/Supplemental/Times New Roman.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf",
    "/usr/share/fonts/truetype/freefont/FreeSerif.ttf",
];

/// Faces to look in for a character the *chosen* font has no glyph for, in
/// order. Every one of them is consulted before a character is given up on, so
/// this is a **chain** and not a candidate list: the two above ask *which face*
/// and stop at the first file that exists, this one asks *what else is there to
/// try* and every file that exists is another character that draws.
///
/// The bug it exists for is Claude Code in the built-in terminal. That interface
/// is drawn out of Miscellaneous Technical and Dingbats — `⏺` on a tool call,
/// `⎿` under its result, `☐`/`☒` for a todo, `✻ ✽ ✢ ✳` for the spinner — and no
/// monospace coding font has any of them. Not Menlo, not SF Mono, and **not a
/// Nerd Font either**: a Nerd Font patch adds the Private Use Area and leaves
/// those two blocks exactly as it found them, so choosing one buys the powerline
/// arrows and leaves `⏺` a tofu. That is the whole of "no matter which font I
/// choose", and why no reordering of [`FONT_CANDIDATES`] could ever have fixed
/// it. Every other terminal draws these because the *platform* falls back for
/// it; SDL_ttf hands us one font and no opinion, so the fallback is here.
///
/// Before any of them comes the editor's own coding face, which
/// [`find_symbol_fonts`] puts first: a theme or a config may choose a font with no
/// arrows and no Greek in it, and the next best thing is the arrow of a face drawn
/// for a cell and at the weight of text.
///
/// The order is coverage, not looks, and the three Apple faces divide the work
/// rather than overlapping: Apple Symbols is the Miscellaneous Technical and
/// arrows workhorse (`⎿ ☐ ☒ ⧉ ↵ ∗`), ZapfDingbats owns the block the spinner
/// frames come out of (`✻ ✽ ✢ ✳ ✓ ✕`), and STIXTwoMath is the only thing on a
/// stock macOS with `⏺` and `⏵`. The last two are what a desktop Linux install
/// normally has, and are broad rather than divided.
///
/// Deliberately no colour emoji font. `Apple Color Emoji` is a bitmap strike
/// that [`Renderer::draw_glyph_in`] cannot tint, so it would put a black
/// rectangle where the tofu was — a worse picture, not a better one, and not
/// what any of these icons are.
pub(crate) const SYMBOL_CANDIDATES: &[&str] = &[
    "/System/Library/Fonts/Apple Symbols.ttf",
    "/System/Library/Fonts/ZapfDingbats.ttf",
    "/System/Library/Fonts/Supplemental/STIXTwoMath.otf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
    // Last, so the faces above keep the symbols they own: whole scripts no
    // coding font carries, which drew as blank cells — Chinese and kana, then
    // Hangul, then Arial Unicode for the long tail. Linux's Noto CJK covers
    // all three.
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
    "/System/Library/Fonts/AppleSDGothicNeo.ttc",
    "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
];

impl Renderer {
    /// The [`FaceKey`] a [`Cut`] names here, on this box.
    ///
    /// [`face_key`] is the arithmetic and this is the *policy*: a prose cut on a
    /// machine with no proportional font is folded back onto the monospace
    /// family before it ever becomes a key. Folding here rather than at the
    /// point a font is opened is what makes the degradation total — the prose
    /// body text then resolves to `self.font`, the same handle the grid uses,
    /// instead of opening a second copy of the same file under a key of its own
    /// and paying for a duplicate glyph cache to draw identical pixels.
    ///
    /// Every caller that turns a `Cut` into a face goes through this, which is
    /// what keeps measuring and painting looking at the same font: they are the
    /// same two lines of decision, written once.
    ///
    /// `font-scale` makes up for a coding font drawn small, and so is taken off
    /// again for the two families that are not it: a theme in VT323 asks for half
    /// as much again, and its tabs and pages are in Inter and Charter as ever.
    pub(crate) fn cut_key(&self, cut: Cut) -> FaceKey {
        let on_box = |size| on_this_box(face_key(size, cut), self.prose_path.as_deref(), self.ui_path.as_deref());
        match on_box(self.point_size) {
            key if key.proportional() => on_box(unscaled(self.point_size, self.look.font_scale)),
            key => key,
        }
    }

    /// Whether `key` names one of the two faces the renderer holds as *fields*
    /// rather than in [`Renderer::faces`] — and if so, which: `Some(false)` for
    /// the plain body face, `Some(true)` for its bold.
    ///
    /// **The one place that question is answered**, and it has two callers that
    /// must never disagree: [`Renderer::face_font`], which decides what
    /// *measures* a character, and [`Renderer::draw_glyph_in`], which decides
    /// what *draws* it. They were two copies of this test once, and a family
    /// added to one and not the other is what set a whole page in the wrong font
    /// while spacing it in the right one.
    ///
    /// Both fields are the *monospace* family at the body size, so a prose key
    /// never lands here: `style` 0 and 1 are mono plain and mono bold — which is
    /// exactly [`FaceKey::body`] — and bit 2 being set puts the key past both and
    /// into the map, which is where every prose face lives.
    pub(crate) fn body_face(&self, key: FaceKey) -> Option<bool> {
        match key.style {
            0 if key.point_size == self.point_size => Some(false),
            1 if key.point_size == self.point_size => Some(true),
            _ => None,
        }
    }

    /// The open face behind `key`, without opening anything.
    pub(crate) fn face(&self, key: FaceKey) -> Option<&Face> {
        match self.body_face(key) {
            Some(false) => Some(&self.body),
            Some(true) => Some(&self.bold),
            None => self.faces.get(&key)?.as_ref(),
        }
    }

    /// Its font.
    pub(crate) fn face_font(&self, key: FaceKey) -> Option<&Font> {
        self.face(key).map(|f| &f.font)
    }

    /// The face `c` is really set in, when the run it came from named `key`.
    ///
    /// The `&self` half of [`substituted`], which is where the decision lives and
    /// why there may only be one of it. This is the *only* caller of that, and
    /// everything that needs to know which face a character belongs to — the
    /// measure, the paint, and the baseline the paint blits against — calls this.
    /// The font is passed as a closure so that the ASCII gate short-circuits
    /// before the lookup happens at all, which is most characters of most pages.
    pub(crate) fn glyph_face(&self, key: FaceKey, c: char) -> FaceKey {
        substituted(key, |k| self.face_font(k), c)
    }

    /// How far below the top of a glyph texture SDL_ttf puts the baseline for
    /// `key`'s face — which is the number that turns a baseline into the
    /// top-left corner a blit wants. Degrades on exactly [`line_in`]'s terms.
    pub(crate) fn face_ascent(&self, key: FaceKey, pct: u16) -> i32 {
        line_in(self.face_font(key), self.line_h, self.ascent, pct).1
    }
}

impl Cut {
    /// The body face at `pct` — what chrome and a prefix are drawn in.
    pub(crate) fn plain(pct: u16) -> Self {
        Self {
            pct,
            bold: false,
            italic: false,
            family: Family::Mono,
        }
    }
}

impl Face {
    /// `font` with nothing rasterised out of it yet.
    fn of(font: Font) -> Self {
        Self {
            advance: metrics(&font).0,
            space: font.pitch(' '),
            font,
            glyphs: HashMap::new(),
            runs: HashMap::new(),
            words: HashMap::new(),
            widths: RefCell::default(),
            ligates: OnceCell::new(),
        }
    }

    /// The texture for `c`, rasterised on first sighting. `None` is a character
    /// this face has no glyph for — cached as a failure by [`glyph_texture`], so
    /// a missing symbol is not sent through FreeType sixty times a second.
    ///
    /// `&mut` on the way out because a blit recolours the texture it is about to
    /// copy, which is the whole of why one white glyph serves every colour on
    /// screen.
    pub(crate) fn glyph(
        &mut self,
        textures: &'static TextureCreator<WindowContext>,
        c: char,
    ) -> Option<&mut Glyph> {
        self.glyphs
            .entry(c)
            .or_insert_with(|| glyph_texture(textures, &self.font, c))
            .as_mut()
    }

    /// The texture for a word of typeset text, set as one string: the letters a
    /// designer moved together are together, and each is where the ones before it
    /// put it and not at the next whole pixel. Letter by letter, a line of Charter
    /// came out three per cent wide with its letters unevenly apart, and a slanted
    /// one half as wide again.
    ///
    /// With a blank each side, for what [`run_texture`]'s is for: a slanted `f`
    /// leans out of its word at both ends, and SDL_ttf counts that as width.
    pub(crate) fn word(
        &mut self,
        textures: &'static TextureCreator<WindowContext>,
        word: &str,
    ) -> Option<&mut (Texture<'static>, u32, u32)> {
        let font = &self.font;
        bounded(&mut self.words, MAX_FACE_WORDS, word, || text_texture(textures, font, &format!(" {word} "))).as_mut()
    }

    /// How far `text`, which is one word or the blanks between two, moves the pen
    /// in this face when it is a proportional one.
    ///
    /// SDL_ttf answers in whole pixels, so a word is measured as a few of itself
    /// in a row and the blanks between them taken off again. Remembered, because
    /// the painter asks again for every word of every frame, and because a
    /// language says the same words over and over.
    pub(crate) fn word_width(&self, text: &str) -> f32 {
        const OF_IT: usize = 4;
        if text.is_empty() || text.starts_with(char::is_whitespace) {
            return self.space * text.chars().count() as f32;
        }
        *bounded(&mut self.widths.borrow_mut(), MAX_FACE_WIDTHS, text, || {
            self.font.width(&format!("{text} ").repeat(OF_IT)) as f32 / OF_IT as f32 - self.space
        })
    }
}

impl FaceKey {
    /// The body cut: the monospace family at the size the grid itself is set in,
    /// plain or bold. The two [`Renderer`] holds as fields rather than in
    /// [`Renderer::faces`] — see [`Renderer::body_face`], which is the reader of
    /// exactly these two keys.
    pub(crate) fn body(point_size: u16, bold: bool) -> Self {
        Self { point_size, style: u8::from(bold) }
    }

    /// Whether this face is the proportional one — bit 2 of [`FaceKey::style`],
    /// read here rather than spelled out at each of the three call sites that
    /// want it.
    pub(crate) fn prose(self) -> bool {
        self.style & 4 != 0
    }

    /// Whether this is the face of the editor's own words.
    pub(crate) fn ui(self) -> bool {
        self.style & 8 != 0
    }

    /// Set word by word at its own widths, and not a cell to a character.
    pub(crate) fn proportional(self) -> bool {
        self.style & 12 != 0
    }

    /// The same cut in the monospace family — same point size, same weight, same
    /// slant, one family over.
    ///
    /// Clearing bit 2 rather than rebuilding a key, so the answer is always a key
    /// the closed space already contains: every caller of this is *substituting*
    /// one face for another, and a substitution that minted a key would grow the
    /// cache past the [`MAX_FACES`] the whole design is bounded by.
    pub(crate) fn mono(self) -> Self {
        Self { style: self.style & !12, ..self }
    }
}

/// The face a [`Cut`] names, given the point size the body is open at.
///
/// The one place a percentage becomes a point size, and it has to stay the one
/// place: a scene *measures* through this and then *draws* through it again, and
/// a second copy of the arithmetic that rounded differently would lay text out
/// in one face and paint it in another.
///
/// The clamp is SDL_ttf's own range and not policy — a zero or negative point
/// size is a font it will not open, so the value that reaches [`open_face`] must
/// already be one it can.
pub(crate) fn face_key(body_point_size: u16, cut: Cut) -> FaceKey {
    FaceKey {
        point_size: scaled(i32::from(body_point_size), cut.pct).clamp(4, 400) as u16,
        style: u8::from(cut.bold)
            | (u8::from(cut.italic) << 1)
            | (u8::from(cut.family == Family::Prose) << 2)
            | (u8::from(cut.family == Family::Ui) << 3),
    }
}

/// The size `point_size` was before a `font-scale` of `pct` was applied to it.
pub(crate) fn unscaled(point_size: u16, pct: i32) -> u16 {
    (f32::from(point_size) * 100.0 / pct.max(1) as f32).round() as u16
}

/// The face `key` names, opening it on first sighting. `None` is a face that
/// would not open — see [`open_face`], which caches that failure.
///
/// Both halves of the bound documented on [`Renderer::faces`] are enforced here
/// and nowhere else, so a second caller (a scene's face pre-pass) cannot grow
/// the cache past what a glyph draw would have.
pub(crate) fn cached_face<'a>(
    faces: &'a mut HashMap<FaceKey, Option<Face>>,
    path: &std::path::Path,
    key: FaceKey,
) -> Option<&'a mut Face> {
    // The key space is closed, so this can only fire if `SCALE_STEPS` grew
    // without `MAX_FACES` growing with it. Clearing rather than refusing to
    // draw keeps that a performance bug instead of a rendering one.
    if faces.len() >= MAX_FACES && !faces.contains_key(&key) {
        faces.clear();
    }
    faces
        .entry(key)
        .or_insert_with(|| open_face(path, key).ok())
        .as_mut()
}

/// The face behind `key`, out of the renderer's fields rather than the renderer:
/// both callers blit what they get, and so hold the canvas at the same time.
/// `held` is [`Renderer::body_face`]'s answer, which is still where the choice
/// is made.
pub(crate) fn face_mut<'a>(
    held: Option<bool>,
    body: &'a mut Face,
    bold: &'a mut Face,
    faces: &'a mut HashMap<FaceKey, Option<Face>>,
    path: &std::path::Path,
    key: FaceKey,
) -> Option<&'a mut Face> {
    match held {
        Some(false) => Some(body),
        Some(true) => Some(bold),
        None => cached_face(faces, path, key),
    }
}

/// `key` as this machine can actually honour it: a prose face on a box with no
/// proportional font becomes the monospace face of the same size and weight.
///
/// The degradation happens *to the key*, before anything is opened, and that is
/// the load-bearing part. Falling back later — at the path, or at the measure —
/// would leave a distinct prose key in the map, so the same file would be opened
/// twice under two names, cached twice, and rasterised twice to draw identical
/// pixels. Folding here means the whole prose half of the key space simply does
/// not exist on such a box: [`Renderer::face_font`] finds the body font in its
/// field, the page is set in the coding font, and nothing anywhere is duplicated.
///
/// Free rather than a method so it can be tested without a window, which is what
/// the rest of the measuring path already manages.
pub(crate) fn on_this_box(key: FaceKey, prose: Option<&std::path::Path>, ui: Option<&std::path::Path>) -> FaceKey {
    if (key.prose() && prose.is_none()) || (key.ui() && ui.is_none()) {
        return key.mono();
    }
    key
}

/// The face one *character* is set in, given the face its run named and a way to
/// find the font behind that face.
///
/// Normally the face it named. The exception is the whole reason this exists: a
/// prose face is a *text* face and its repertoire stops not far past the Latin
/// alphabet, so a curriculum's status marks `□` and `✓`, org-modern's heading
/// bullets `● ○ ■ ▸ ◊` and most of the arrow and set notation a mathematics
/// document is made of have no glyph in Charter at all. What a face draws for a
/// character it does not map is its `.notdef`, and the two faces disagree about
/// what that looks like — nothing at all in SFNSMono, a hollow box in Charter —
/// which is why one bug wore two disguises: stray indentation on the cell grid,
/// and a page reading `▯▯ 0/2` where the checkboxes should be. The monospace
/// list is picked for coverage where the prose list is picked for reading (see
/// [`FONT_CANDIDATES`] against [`PROSE_CANDIDATES`]) and carries every one of
/// them, so the character is set in [`FaceKey::mono`] of the same cut.
///
/// ponytail: **one** face deep, not a chain down [`FONT_CANDIDATES`]. Ceiling: a
/// character neither the prose face nor the coding face carries is still a
/// `.notdef` — `☐`, `☑` and `◉` are exactly that on a current macOS, which is
/// why `org-modern.lisp` and `math.lisp` already pick their glyphs out of what
/// SFNSMono has rather than out of what Emacs has. Upgrade path is to walk the
/// list, and the thing it costs is the closed key space: a family is one bit
/// today because there are two of them, and an *n*th face is `MAX_FACES` times
/// *n* unless the fallback face is resolved to a single extra key first.
///
/// **This is the one place a substitution is decided**, for exactly the reason
/// [`Renderer::body_face`] is the one place its question is decided, and it is
/// the same hazard wearing a different hat. [`Renderer::glyph_face`] is its only
/// caller, and *that* has two: [`Measure::advance`], which decides what
/// **measures** a character, and [`Renderer::draw_glyph`], which decides what
/// **draws** it. A second copy of this test in either one would reserve a
/// Charter advance for a glyph blitted out of the coding face — the `doesnotget`
/// bug with a smaller blast radius and no easier to see.
///
/// # The frame digest
///
/// A substitution changes the *key*, and the key is what the painter folds into
/// the digest: [`Renderer::draw_glyph_in`] marks `(point_size, style)` for every
/// glyph it blits, whichever face held it, and clearing the family bit changes
/// `style`. So the digest moves with the picture, which is the property
/// [`Renderer::drawn`] needs and the one a face swapped silently would break.
/// It is also why one blit for all three faces is the safer shape and not merely
/// the shorter one: when the body cuts marked a word of their own, a character
/// substituted *onto* one of them changed the digest by changing which word was
/// folded, which is true by luck rather than by construction.
///
/// # The ASCII gate
///
/// `find_glyph` is a C call into FreeType's character map, and this runs for
/// every visible character of every frame, so nothing that cannot need a
/// substitution is allowed to pay for one — the gate short-circuits before the
/// font is even *found*, which is a hash lookup of its own. It is sound because
/// every face in [`PROSE_CANDIDATES`] is a general-purpose text face covering
/// the whole of printable ASCII; that is a property of *that list*, not of
/// ASCII, and `the_prose_face_covers_every_printable_ascii_character` is where
/// it is checked against the face actually on the box. Adding a display face, an
/// icon face or a subsetted webfont to the list would make an unmapped `$`
/// possible and the gate would then be hiding it. The fix in that case is to
/// delete the gate, not to widen it.
pub(crate) fn substituted<'a>(
    key: FaceKey,
    named: impl FnOnce(FaceKey) -> Option<&'a Font>,
    c: char,
) -> FaceKey {
    if c.is_ascii() || !key.proportional() {
        return key;
    }
    match named(key) {
        Some(f) if !f.has(c) => key.mono(),
        // A face that would not open answers `None` here, and is left alone: it
        // is already measured on the grid metric and drawn as whatever
        // `open_face` eventually decides, and substituting on no evidence would
        // move a whole page into the coding font the first time an em dash went
        // past.
        _ => key,
    }
}

/// The file a [`FaceKey`] is opened from.
///
/// A family is *which file*, and nothing else: size, weight and slant are all
/// settings applied to a font already open, which is why only this one of the
/// four needs a path at all.
///
/// A prose key with no prose font falls back to the monospace face rather than
/// to nothing, on exactly the terms [`advance_in`] falls back to the body
/// metric: a page in the wrong typeface is a page you can read and complain
/// about, and a page that would not draw is a bug report with no picture in it.
/// It is also nearly unreachable — [`Renderer::cut_key`] folds the family back
/// onto mono before a key is built — so this is the brace to that belt, for the
/// caller that builds a key by hand.
pub(crate) fn face_file<'a>(
    key: FaceKey,
    mono: &'a std::path::Path,
    prose: Option<&'a std::path::Path>,
    ui: Option<&'a std::path::Path>,
) -> &'a std::path::Path {
    match key {
        k if k.ui() => ui.unwrap_or(mono),
        k if k.prose() => prose.unwrap_or(mono),
        _ => mono,
    }
}

/// Open faces [`Renderer::faces`] will hold. Every step of a document's and of an
/// application's page times twelve, and of the chrome's times eight, which is
/// the whole key space, so reaching it means the steps grew and this did not.
///
/// Eight and not four since prose arrived: four steps × two weights × two
/// slants × **two families**. That is the entire cost of a second typeface and
/// it is a doubling of a closed number rather than a door opened — the family
/// is [`Family`], which has two variants and no way to acquire a third from a
/// config, so nothing a document can say moves this. A family named by *string*
/// would have made the same product unbounded, which is the whole argument for
/// the enum.
pub(crate) const MAX_FACES: usize = (SCALE_STEPS.len() + scene::PAGE_STEPS.len()) * 12 + UI_STEPS.len() * 8;

/// Glyph textures one [`Face`] will cache. At two hundred and fifty-six
/// characters and a few kilobytes each this is a few megabytes across every
/// face that could exist, and a config using `scale` for headings opens two or
/// three of them holding a few dozen glyphs apiece.
pub(crate) const MAX_FACE_GLYPHS: usize = 256;

/// Words one [`Face`] will cache, which is more than a page of small print holds
/// on a large display. At a dozen kilobytes each this is some ten megabytes for
/// the face a document's text is set in, and next to nothing for its headings'.
pub(crate) const MAX_FACE_WORDS: usize = 1024;

/// Widths of words one [`Face`] will remember: a long document's whole vocabulary,
/// for less than one of its textures.
const MAX_FACE_WIDTHS: usize = 8192;

/// A font at one size and style, with an empty glyph cache in front of it.
///
/// Fallible rather than optional, and that is what lets the *body* face come out
/// of here too: [`Renderer::new`] and [`Renderer::sync`] have to report a coding
/// font that will not open — there is nothing to fall back to and every cell of
/// every buffer is set in one — while [`cached_face`] throws the reason away and
/// caches the `None`, so a missing file is not re-`stat`ed sixty times a second.
/// One opener for both; the two callers differ only in what they do with a
/// refusal.
pub(crate) fn open_face(path: &std::path::Path, key: FaceKey) -> anyhow::Result<Face> {
    let (bold, italic) = (key.style & 1 != 0, key.style & 2 != 0);
    if let (true, Some(file)) = (key.ui() && bold, semibold(path, italic)) {
        return open_cut(&file, false, false, f32::from(key.point_size)).map(Face::of);
    }
    open_cut(path, bold, italic, f32::from(key.point_size)).map(Face::of)
}

/// Where a font file lives on this machine. Searched in order, and the *user's*
/// directory is first so a face installed by hand wins a name collision with a
/// system one — which is the whole reason anybody installs one there.
const FONT_DIRS: &[&str] = &[
    "~/Library/Fonts",
    "/Library/Fonts",
    "/System/Library/Fonts",
    "/System/Library/Fonts/Supplemental",
    "~/.local/share/fonts",
    "~/.fonts",
    "/usr/share/fonts",
    "/usr/local/share/fonts",
];

/// Every fixed-width face installed on this machine, as `(family, path)`,
/// sorted by family and with duplicate families dropped.
///
/// Monospace only, and tested by *opening* each file rather than by guessing
/// from its name: "Menlo" and "Andale Mono" agree about nothing except being
/// monospace, and a name-pattern filter is the kind of heuristic that offers you
/// Helvetica and hides Iosevka. `face_is_fixed_width` is FreeType's answer to
/// exactly this question and it is already linked in.
///
/// The cost is opening every font file once — a few hundred on a full macOS,
/// and a few hundred milliseconds. Paid on the first `M-x choose-font` of a
/// session and never again, because the caller caches it; that is why this is a
/// plain function rather than a `OnceLock`, since a user who installs a font
/// mid-session should be able to get a fresh list without restarting.
///
/// One entry per *file*: a `.ttc` collection holds several faces and only face
/// zero is opened, which is the regular in every collection that matters here.
/// Its ceiling is a family whose regular lives at a non-zero index, which would
/// show up under the collection's first family name.
///
/// ponytail: no recursion into subdirectories. Ceiling: a Linux box that files
/// fonts under `/usr/share/fonts/truetype/dejavu/`, where this finds nothing.
/// The upgrade path is `walkdir`, or six lines of manual stack — worth adding
/// the day somebody runs this on Linux, and not before.
pub fn monospace_fonts() -> Vec<(String, PathBuf)> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    // The bool is "not the regular weight", which is what the sort below wants.
    let mut found: Vec<(String, PathBuf, bool)> = Vec::new();
    let installed = FONT_DIRS.iter().filter_map(|dir| match dir.strip_prefix("~/") {
        Some(rest) => home.as_ref().map(|h| h.join(rest)),
        None => Some(PathBuf::from(dir)),
    });
    // The shipped one last, so that somebody's own copy of it wins.
    for dir in installed.chain([shipped_fonts()]) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !matches!(ext.as_str(), "ttf" | "ttc" | "otf" | "otc") {
                continue;
            }
            // At a fixed, small size: this only asks the face two questions
            // about itself, and rasterising it at the body size to throw it away
            // would multiply the scan's cost for nothing.
            let Ok(font) = Font::open(&path, 0, 12.0) else {
                continue; // a file in a font directory that is not a font
            };
            if !font.fixed_width() {
                continue;
            }
            if let Some(family) = font.family() {
                // A family arrives once per *file*, and a family shipped as
                // separate weights is several files: "Courier New" is
                // `Courier New.ttf` and `Courier New Bold.ttf`, both answering
                // the same family name. Keeping whichever sorted first set the
                // editor in Courier New Bold. The style name is the tiebreak,
                // and the regular is the one anybody choosing a family means:
                // [`source`] finds the rest of the family from it.
                let regular = cut_named(&font.style()) == Some((false, false));
                found.push((family, path, !regular));
            }
        }
    }
    // Family first, then the regular ahead of the rest of its weights, so the
    // `dedup` below keeps the one to open. `sort_by` is stable, so files within
    // one weight stay in directory order — which is the order `FONT_DIRS` puts
    // the user's own directory first in.
    found.sort_by(|a, b| {
        a.0.to_lowercase()
            .cmp(&b.0.to_lowercase())
            .then(a.2.cmp(&b.2))
    });
    found.dedup_by(|a, b| a.0 == b.0);
    found.into_iter().map(|(name, path, _)| (name, path)).collect()
}

/// The process's SDL_ttf context.
///
/// One for the whole process rather than one leaked per [`Renderer`], which is
/// what it was and what made "one `Renderer` per process" a documented ceiling.
/// It never needed to be: `Sdl3TtfContext` is a zero-sized handle onto a C
/// library that counts its own initialisations, so a second frame's `init` was
/// only ever bumping that count — and leaking the handle so the `Font`s it hands
/// out can be `'static` is a decision about the *process*, not about a window.
///
/// Never quit, deliberately and now honestly: every open face borrows from this
/// for `'static`, and the moment none of them is alive is the moment the process
/// exits. A `OnceLock` is the shape that says so.
///
/// Fallible on the first call and infallible after. [`Renderer::new`] is where
/// the first font is opened, so a broken FreeType is still an error the app can
/// print rather than a panic in the middle of a frame.
pub(crate) fn ttf() -> anyhow::Result<&'static Sdl3TtfContext> {
    static TTF: OnceLock<Sdl3TtfContext> = OnceLock::new();

    // The fast path, and the only one taken after the first font is opened.
    if let Some(ctx) = TTF.get() {
        return Ok(ctx);
    }

    // ...and the slow one is behind a lock, because `sdl3::ttf::init` must not be
    // called by two threads at once. This is not defensiveness about a C library
    // in the abstract; it is a specific bug in a specific function.
    // `Sdl3TtfContext::new` reads:
    //
    //     if TTF_COUNT.fetch_add(1, Relaxed) == 0 { TTF_Init(); }
    //     Ok(Self)
    //
    // so the *second* caller bumps the count, sees it was not zero, and returns
    // `Ok` immediately — without waiting for the first caller's `TTF_Init` to
    // finish. It then loads a font against a library that is still starting up,
    // and `load_font` fails. That is what
    // `the_prose_face_opens_and_sets_the_same_words_unlike_the_mono_one` was
    // catching about one run in six under a loaded suite, and it was catching
    // something real: two frames opening their first face at once is the same
    // race, with a blank window instead of a red test.
    //
    // A `Mutex` and not `OnceLock::get_or_init`, because the init is *fallible*
    // and that closure cannot carry an error — a font that will not open has to
    // stay an error the application prints, which is the whole point of the
    // paragraph above this function. `get_or_try_init` is the shape this wants
    // and it is still unstable.
    //
    // The lock is also what makes the `get_or_init` below always the first: the
    // losing thread would otherwise have its context *dropped*, and dropping one
    // decrements the same count and calls `TTF_Quit` when it reaches zero.
    static GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _gate = GATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

    // Re-checked under the lock: whoever held it before us may have done the work.
    if let Some(ctx) = TTF.get() {
        return Ok(ctx);
    }
    let ctx = sdl3::ttf::init().map_err(|e| anyhow::anyhow!("SDL_ttf init: {e}"))?;
    Ok(TTF.get_or_init(move || ctx))
}

/// The cell a font makes, and the height of its lines.
pub(crate) fn metrics(font: &Font) -> (i32, i32) {
    ((font.pitch('M').round() as i32).max(1), font.line_spacing().max(1))
}

/// Retina windows report a drawable larger than the window; render at that
/// scale so text is sharp instead of upscaled.
pub(crate) fn dpi_scale(canvas: &WindowCanvas) -> f32 {
    // The dummy driver's display has a pixel to a point, and most people's has
    // four. A picture taken without a window can be of the second.
    static PRETEND: OnceLock<Option<f32>> = OnceLock::new();
    if let Some(n) = PRETEND.get_or_init(|| std::env::var("ZEMACS_DENSITY").ok()?.parse().ok()) {
        return n.clamp(1.0, 4.0);
    }
    let win = canvas.window();
    let (logical, _) = win.size();
    let (drawable, _) = win.size_in_pixels();
    if logical == 0 {
        1.0
    } else {
        (drawable as f32 / logical as f32).max(1.0)
    }
}

pub(crate) fn scale_point_size(font_size: f32, scale: f32) -> u16 {
    (font_size * scale).round().clamp(4.0, 400.0) as u16
}

pub(crate) fn find_font() -> anyhow::Result<PathBuf> {
    // Memoised, because `Renderer::sync` asks on every frame it draws and the
    // answer cannot change: the environment is read once at exec and the
    // candidate list is a constant, so every ask after the first was a `stat`
    // per candidate to arrive at the path it already had. Only the success is
    // remembered — a failure is a session with no font at all, which is not a
    // state worth caching.
    static FOUND: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    if let Some(p) = FOUND.get() {
        return Ok(p.clone());
    }
    let found = find_font_uncached()?;
    Ok(FOUND.get_or_init(|| found).clone())
}

fn find_font_uncached() -> anyhow::Result<PathBuf> {
    if let Some(p) = std::env::var_os("ZEMACS_FONT") {
        let p = PathBuf::from(p);
        anyhow::ensure!(p.is_file(), "$ZEMACS_FONT is not a file: {}", p.display());
        return Ok(p);
    }
    std::iter::once(shipped_fonts().join(SHIPPED_FONT))
        .chain(FONT_CANDIDATES.iter().map(PathBuf::from))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "no monospace font found. Tried {SHIPPED_FONT} in {}, and:\n  {}\nSet $ZEMACS_FONT to a .ttf/.ttc to override.",
                shipped_fonts().display(),
                FONT_CANDIDATES.join("\n  ")
            )
        })
}

/// The face a scene's prose is set in, or `None` when the box has none of them.
///
/// **`None` rather than an error**, which is the one place this departs from
/// [`find_font`]. A missing monospace font is fatal because every cell of every
/// buffer is drawn in one and there is nothing to fall back to; a missing prose
/// font is a page set in the coding font, which is uglier and entirely legible.
/// A document in the wrong font beats a document that will not draw, and
/// refusing to start an editor over a font only scenes use would be the wrong
/// trade by a distance.
///
/// Searched once, at startup, and remembered as a path — so a box with none of
/// these does not `stat` eight files every time a face opens. That is the same
/// discipline [`open_face`] applies one level down, where a font that will not
/// open is a `None` in the cache rather than a retry every frame.
///
/// `$ZEMACS_PROSE_FONT` naming something that is not a file *is* an error, and
/// deliberately not a silent fall-through to the list: somebody who set it
/// meant it, and a typo that quietly drew the whole page in Menlo is exactly
/// the sort of thing you spend an evening not finding.
pub(crate) fn find_prose_font() -> anyhow::Result<Option<PathBuf>> {
    // Remembered, as [`find_font`] is: `sync` asks every frame.
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    if let Some(p) = FOUND.get() {
        return Ok(p.clone());
    }
    let found = match std::env::var_os("ZEMACS_PROSE_FONT").map(PathBuf::from) {
        Some(p) => {
            anyhow::ensure!(p.is_file(), "$ZEMACS_PROSE_FONT is not a file: {}", p.display());
            Some(p)
        }
        None => PROSE_CANDIDATES.iter().map(PathBuf::from).find(|p| p.is_file()),
    };
    Ok(FOUND.get_or_init(|| found).clone())
}

/// The face of the editor's own words where the look asks for a sans: the shipped
/// one, or the nearest thing the machine has. `None` is the coding font.
pub(crate) fn find_ui_font() -> Option<PathBuf> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOUND.get_or_init(ui_font_uncached).clone()
}

fn ui_font_uncached() -> Option<PathBuf> {
    std::iter::once(shipped_fonts().join(SHIPPED_UI_FONT))
        .chain(["/System/Library/Fonts/HelveticaNeue.ttc", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"].map(PathBuf::from))
        .find(|p| p.is_file())
}

/// The shipped coding face and then every [`SYMBOL_CANDIDATES`] file this box has,
/// in the order they are named.
///
/// `find` in the other two finders and `filter` here, which is that list's
/// "chain, not candidates" spent. No error and no `Option`: an empty chain is a
/// box with none of them, and that is the picture there was before any of this
/// existed rather than a reason to refuse to start.
pub(crate) fn find_symbol_fonts() -> Vec<PathBuf> {
    std::iter::once(shipped_fonts().join(SHIPPED_FONT))
        .chain(SYMBOL_CANDIDATES.iter().map(PathBuf::from))
        .filter(|p| p.is_file())
        .collect()
}

/// The size to set a borrowed symbol at, in a face of `point_size` whose cells are
/// `cell` pixels wide.
///
/// A coding font's cell is six tenths of its size, near enough always, and symbols
/// are drawn to go with that. VT323's is four tenths: at its size a bullet was as
/// wide as two of its letters, and lay over the next one.
pub(crate) fn symbol_size(point_size: u16, cell: f32) -> u16 {
    ((cell / 0.6).round() as u16).clamp(1, point_size.max(1))
}

/// The first face in `paths` with a glyph for `c`, opened at `point_size` if it
/// was not already, or `None` when the chain has run out.
///
/// The chain is walked with [`Font::has`] and not by rasterising and
/// looking at the result, because **SDL_ttf does not refuse a character the font
/// has no glyph for**: it rasterises `.notdef` and hands back a perfectly valid
/// surface with a tofu box in it. That is what [`glyph_texture`]'s `None`
/// really means — an upload that failed — and reading it as "no such glyph" is
/// the mistake that made this bug invisible for as long as it was. [`Font::has`]
/// is the only honest question, and it is the same one [`substituted`] asks one
/// screenful up.
///
/// Two passes over the chain rather than one, because a `&mut` taken inside the
/// search cannot outlive it: the first opens faces until one has the glyph, the
/// second goes back for it. The cost is a second hash lookup on a path that has
/// already opened a font file.
pub(crate) fn symbol_face<'a>(
    cache: &'a mut HashMap<(usize, u16), Option<Face>>,
    paths: &[PathBuf],
    point_size: u16,
    c: char,
) -> Option<&'a mut Face> {
    // The file's first face: see [`Renderer::symbols`] for why a symbol is set
    // upright and unemboldened whatever the run around it asked for.
    let found = (0..paths.len()).find(|&i| {
        cache
            .entry((i, point_size))
            .or_insert_with(|| Font::open(&paths[i], 0, f32::from(point_size)).ok().map(Face::of))
            .as_ref()
            .is_some_and(|face| face.font.has(c))
    })?;
    let face = cache.get_mut(&(found, point_size))?.as_mut()?;
    // The same cap the scaled faces are held to, and for the sharper reason: a
    // fallback face is reached only by characters the chosen font gave up on, so
    // its repertoire is a handful of icons rather than a document's.
    if face.glyphs.len() >= MAX_FACE_GLYPHS && !face.glyphs.contains_key(&c) {
        face.glyphs.clear();
    }
    Some(face)
}

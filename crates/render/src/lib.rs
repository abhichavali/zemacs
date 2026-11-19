//! zemacs-render — the SDL3 window and text renderer.
//!
//! The whole frame is drawn with two primitives: filled rectangles
//! (`Canvas::fill_rect`) and single-glyph textures blitted at monospace cell
//! positions. That is *why* SDL instead of a GPU text stack: the cursor, the
//! visual selection, the current-line highlight and the modeline — bevel and
//! all — are just rects, and the text is a grid — no shaping, no atlas, no
//! pipeline.
//!
//! Glyphs are cached one texture per `char`, rasterised white/blended once and
//! recoloured per draw with `set_color_mod`. So a frame costs one `copy` per
//! visible cell and zero rasterisation after the first sighting of a character.
//! The cache is thrown away when the font size (or the display's DPI) changes.
//!
//! Everything is measured in *cells*: `cell_w` is the font's advance for `'M'`
//! and `line_h` is `recommended_line_spacing()`. Layout therefore assumes a
//! monospace font; the font search below only offers monospace faces.
//!
//! A *character* is not a cell. `漢` and `😀` are two cells wide, a combining
//! mark is zero, and [`char_cells`] is the only thing allowed to have an opinion
//! about which. Every offset crossing into core stays a **character** index —
//! that is what the rope, the markers and the whole Lisp API are counted in —
//! and [`expand_line`] is the one place the two units meet.
//!
//! One `Renderer` is one OS window, drawing one [`zemacs_core::Frame`]. Where
//! the panes go is not decided here: [`Renderer::render`] asks `Frame::panes`
//! for rectangles inside [`Renderer::content_area`] and draws a document, a
//! cursor and a modeline into each, so the renderer and the app's mouse
//! hit-testing are reading the same arithmetic rather than two copies of it.
//!
//! A line wider than its pane is never allowed to bleed into the next one.
//! [`zemacs_core::LineOverflow`] picks which way it is contained: `Truncate`
//! cuts it and puts a marker glyph in the last column, `Wrap` continues it on
//! the rows below. Scrolling stays by *buffer line* either way — core owns
//! `Window::scroll` — so a wrapped line taller than the room left in the pane
//! is simply cut at the bottom edge, which is what Emacs does too.
//!
//! There is one thing a pane can show that is not a grid: a **scene**, a tree
//! laid out in pixels by `crates/gui` and painted by [`Renderer::draw_scene`].
//! It is a second *layout*, not a second renderer — the faces, the glyph cache,
//! the image uploads, the clip and the frame digest are all the ones above, and
//! `docs/gui.org` says why that is the constraint the whole design was built
//! around. See the scene section near the foot of this file.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use sdl3::pixels::{Color, PixelFormat};
use sdl3::rect::Rect;
use sdl3::render::{BlendMode, Texture, TextureCreator, WindowCanvas};
use sdl3::surface::Surface;
use sdl3::ttf::{Font, Hinting, Sdl3TtfContext};
use sdl3::video::WindowContext;
use zemacs_core::display::{
    char_cells, display_subs, expand_line, on_line, str_cells, substitute, visual_col, wrap_breaks,
    wrap_row_of, wrap_row_range,
};
use zemacs_core::modeline;
use zemacs_core::{
    dashboard::Row as Dash, fold_hiding, fold_starts_in, Buffer, BufferId, BufferKind,
    CompletionStyle, Editor, FaceStyle, HlKind, Image, ImageId, LineOverflow, Mode, Overlay,
    Completion, ContextMenu, Settings, Span, Theme, Window,
};
// `zemacs_gui::Rect` is deliberately not imported: `Rect` in this file is
// SDL's, and three rectangle types in one namespace is how a blit ends up in
// the wrong coordinate space. The scene's is spelled out where it is used.
use zemacs_gui::{
    FaceId, Family, Frame as SceneFrame, Layout, Measure, Node, Run, Scene, Style,
};
use zemacs_term::Screen;

/// Outer margin, in pixels, around the text area and inside the modeline.
const PAD: i32 = 8;

/// Vertical breathing room inside a completion popup. Half of [`PAD`], because
/// a full one between every rule and row makes the box look inflated.
const PADV: i32 = 4;

/// Most candidate rows a popup will ever ask for. The real count is also capped
/// by what fits above the document — see [`bottom_popup`] / [`center_popup`].
const POPUP_ROWS: usize = 10;

/// Centered popup width as a percentage of the window, then clamped to these
/// column counts so it is neither a slit on a small window nor a full-bleed
/// banner on a 5K one.
const CENTER_PCT: i32 = 66;
const CENTER_MIN_COLS: i32 = 40;
const CENTER_MAX_COLS: i32 = 100;

/// Alpha of the scrim painted over the frame before a popup. Enough to push the
/// document back, not enough to hide it.
const DIM_ALPHA: u8 = 130;

/// Corner radius of a floating panel, in physical pixels.
///
/// One number for every panel, because they are one surface — a reader who has
/// learnt what a floating box looks like in this editor should not have to learn
/// it again for the next one. Six: enough to read as deliberate at any density,
/// small enough that a panel eight text rows tall does not start to look like a
/// lozenge. Not scaled by DPI, and that is on purpose — a radius is a *shape*
/// rather than a measure of text, and the same six pixels reads as the same
/// softness on a 1× display and a 2× one, where twelve would read as a bubble.
const PANEL_RADIUS: i32 = 6;

/// Drawn on the visible head of a fold. Emacs writes `...`; one ellipsis costs
/// one column instead of three and reads the same, which matters because it is
/// spent out of the line's own text.
const FOLD_MARKER: char = '…';

/// Monospace faces to try, in order. Earlier entries win.
///
/// The order is coverage-driven, not preference-driven: the dashboard banner is
/// box-drawing art (`█ ╔ ═ ╝ ▸`) and Monaco is missing the double-line box
/// glyphs, so it sits *below* Menlo even though it is the prettier terminal
/// face at small sizes.
const FONT_CANDIDATES: &[&str] = &[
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
const PROSE_CANDIDATES: &[&str] = &[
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
const SYMBOL_CANDIDATES: &[&str] = &[
    "/System/Library/Fonts/Apple Symbols.ttf",
    "/System/Library/Fonts/ZapfDingbats.ttf",
    "/System/Library/Fonts/Supplemental/STIXTwoMath.otf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
];

pub struct Renderer {
    canvas: WindowCanvas,

    // ponytail: the `TextureCreator` is leaked so `Texture` gets a `'static`
    // lifetime instead of forcing a self-referential struct (it normally borrows
    // from the canvas we would have to store beside it). Ceiling: a closed frame
    // leaves its creator — one `Rc` and a pointer — behind for good, and it is
    // *because* nothing will ever drop that `Rc` that [`Drop`] has to take the
    // SDL renderer and window down by hand. Upgrade path: `self_cell`/
    // `ouroboros`, or the sdl3 `unsafe_textures` feature (which would also leak
    // into the app crate).
    //
    // The TTF context was leaked the same way and per renderer, which is what
    // made "one `Renderer` per process" a ceiling of a C library that is global
    // whatever we do. It is one [`ttf`] for the whole process now, so a second
    // frame costs a refcount rather than a documented restriction.
    textures: &'static TextureCreator<WindowContext>,

    font_path: PathBuf,
    /// The proportional face a scene's prose is set in, or `None` on a box that
    /// has none of [`PROSE_CANDIDATES`].
    ///
    /// Searched once, in [`Renderer::new`], because the answer cannot change
    /// while the process runs and because a `None` re-derived per face would be
    /// eight `stat`s a frame. `None` is not a hole in the renderer: it folds a
    /// prose cut back onto the mono face in [`Renderer::cut_key`], so a page on
    /// such a box is set in the coding font and draws.
    prose_path: Option<PathBuf>,
    /// The [`SYMBOL_CANDIDATES`] this box actually has, in order — the chain a
    /// character none of the chosen faces has a glyph for is looked up in. Empty
    /// on a box with none of them, which is exactly the behaviour this whole
    /// mechanism replaced: a tofu, drawn once and never explained.
    ///
    /// Searched once, in [`Renderer::new`], on [`Renderer::prose_path`]'s
    /// reasoning and for the same saving.
    symbol_paths: Vec<PathBuf>,
    /// Point size the font is currently open at — already multiplied by the
    /// display scale, so it is *not* `settings.font_size`.
    point_size: u16,

    /// The body face, and the same file emboldened. SDL_ttf's bold is a style
    /// on the `Font`, so real and bold text cannot come from one handle — and
    /// the rasterised glyphs differ, so they cannot share a cache either.
    ///
    /// Two [`Face`]s rather than two fonts standing beside two `HashMap`s, which
    /// is what these were. A font and the textures rasterised out of it die
    /// together — that is the invariant [`Face`] exists to state — so the pair is
    /// one value in all three places it occurs: here, in [`Renderer::faces`], and
    /// in the single blit [`Renderer::draw_glyph_in`] serves all of them with.
    body: Face,
    bold: Face,
    /// Every *other* face: any size an overlay's `scale` asked for, italic at
    /// any size, and every cut of the prose family a scene names. See [`Face`]
    /// for what one is and [`Renderer::body_face`] for the split.
    ///
    /// The two fields above are not folded in here, deliberately. They are the
    /// faces the editor draws essentially all of its text in — every buffer,
    /// the modeline, every popup — and their cost is a property of the document
    /// rather than of anyone's config. This map's is the opposite: it exists
    /// only because a config asked for typesetting, and every dimension of it is
    /// therefore something policy can be held to a bound on.
    ///
    /// Which is also why [`MAX_FACE_GLYPHS`] applies here and not to them: the
    /// body face's repertoire is *the document's*, and a page of CJK holds more
    /// distinct characters than any cap sized for a heading. Capping it would
    /// empty and re-rasterise the whole screen every frame — the eviction below
    /// is a bound on speculation, not on what you are looking at.
    ///
    /// **The bound.** The key space is closed by [`SCALE_STEPS`] × two weights ×
    /// two slants × two families = 32, of which the mono body's plain and bold
    /// live above, so at most 30 faces are ever open here; [`MAX_FACES`] is the
    /// assertion of that. Each holds at most [`MAX_FACE_GLYPHS`] textures and
    /// empties itself rather than growing past it. `None` records a face that
    /// would not open, so it is not retried every frame. All of it is dropped by
    /// [`Renderer::sync`], exactly as the body caches are, since a font-size or
    /// DPI change makes every pixel of it stale.
    ///
    /// The prose *body* face lives in here rather than in a field of its own,
    /// unlike the mono body face, and that is the honest place for it: it is
    /// open only because a scene is on screen, which is the condition every
    /// other entry in this map shares.
    faces: HashMap<FaceKey, Option<Face>>,
    /// The [`SYMBOL_CANDIDATES`] chain, opened on demand: `(index into
    /// [`Renderer::symbol_paths`], point size)` to the face.
    ///
    /// **Not a [`FaceKey`]**, and that is the point rather than an omission.
    /// `faces` is bounded by a key space that is closed by construction, and
    /// `a_substitution_reuses_a_face_key_the_cache_bound_already_counted` is the
    /// standing guard on it: a fallback that minted a key of its own — a third
    /// family bit — would push the live set past a [`MAX_FACES`] sized for that
    /// space, and [`cached_face`] would answer by emptying the whole cache and
    /// re-rasterising the screen every few frames, forever. A chain that lives
    /// in its own map cannot do that to a bound it is not counted in.
    ///
    /// Weight and slant are not in the key either: these are symbol faces, where
    /// FreeType's synthetic bold is a smear and its italic a shear applied to a
    /// shape that has no weight axis to move along. A bold `⏺` is a fatter dot
    /// and nothing else, so all four cuts share one face and one set of textures.
    ///
    /// Bounded on [`Renderer::faces`]'s terms, one map over: the size component
    /// is a [`SCALE_STEPS`] multiple of the body size and the index component is
    /// a const list, so between two [`Renderer::sync`] clears at most
    /// `SYMBOL_CANDIDATES.len() * SCALE_STEPS.len()` faces are open, each capped
    /// at [`MAX_FACE_GLYPHS`] textures.
    symbols: HashMap<(usize, u16), Option<Face>>,
    /// One texture per overlay image, keyed the way core keys the pixels — by
    /// what produced them. So a second `org-latex-preview` over the same buffer
    /// re-uses these rather than re-uploading a screenful of equations, which is
    /// the whole reason the id is a hash of the job and not a counter.
    ///
    /// `None` records an upload that failed, so it is not retried every frame.
    /// Swept once a frame by [`evict_images`], which is where the lifetime of an
    /// entry is written down: core's bitmap is the only thing keeping one alive.
    images: HashMap<ImageId, Option<Texture<'static>>>,
    /// One alpha mask per corner radius — see [`corner_texture`].
    ///
    /// Keyed by radius and not by anything else, which is the whole reason a
    /// rounded box costs a lookup rather than a rasteriser: the mask is white,
    /// and the colour arrives at blit time through `set_color_mod`, exactly as a
    /// glyph's does. So every panel on screen at every colour shares one 2r×2r
    /// texture, and in practice there is exactly one entry in here.
    ///
    /// Not dropped by [`Renderer::sync`], unlike the font caches: a radius is in
    /// physical pixels and does not move when the point size or the DPI does.
    /// `None` records a mask that would not upload, so it is not retried every
    /// frame — and a box whose mask is missing draws square rather than not at
    /// all, which is the same failure contract [`Renderer::blit_image`] has.
    corners: HashMap<i32, Option<Texture<'static>>>,
    /// The last scene laid out, and the fingerprint of what it was laid out
    /// *for* — see [`scene_key`], which is where the staleness question is
    /// actually decided.
    ///
    /// ponytail: one slot, so two panes showing scenes at once take turns
    /// evicting each other and both relay out every frame. That is exactly the
    /// cost of having no cache at all, which is what this replaced, so the
    /// degradation is to the old behaviour rather than to a wrong picture — and
    /// one scene on screen is the case `math-code-edit`'s split has today.
    /// Upgrade path: key it by `WindowId`, and drop the entries for windows the
    /// frame did not draw.
    scenes: Option<(u64, Layout)>,
    /// Digest of every draw call `render` has made this frame, and the digest of
    /// the frame that is actually on screen. Equal means the picture did not
    /// change and [`Renderer::present`] can be skipped — which is the whole
    /// reason they exist, because a present blocks until the next vertical blank
    /// and that is where a keystroke's latency goes.
    ///
    /// Folded *inside the draw primitives* rather than computed from the editor,
    /// and that is the load-bearing part: there is no list of "fields that mean a
    /// redraw" to keep in step with the renderer. Everything that reaches the
    /// canvas — the clear, `fill`, the two glyph blits, an image, and the clip
    /// that decides what any of them are allowed to touch — goes through `mark`,
    /// so a visible change cannot fail to be noticed.
    ///
    /// The one rule it cannot enforce for itself: a new primitive that talks to
    /// `self.canvas` has to fold itself in too, or its pixels become invisible
    /// to this. `grep 'self.canvas'` in this file is the whole audit.
    ///
    /// `None` means "nothing has been shown yet, or somebody invalidated it",
    /// which forces the next present.
    drawn: u64,
    shown: Option<u64>,
    /// Draw calls in the last frame — one per glyph, fill, blit and clear. Only
    /// [`Renderer::draw_calls`] reads it, and only the perf report reads that,
    /// but it costs an increment on a path that is already touching the GPU.
    draws: u32,
    cell_w: i32,
    line_h: i32,
    /// `Settings::line_spacing` as last synced, and the pixels it puts *above*
    /// the glyphs of a body row — half the extra, so text sits centred in a row
    /// taller than its font. [`Renderer::draw_glyph`] is the one place it is
    /// spent; `ascent` already includes it, so everything placed off the
    /// baseline (images, LaTeX) moves with the text.
    line_pct: i32,
    lead: i32,
    /// All of that extra, `line_h` minus the font's own height — what a box-
    /// drawing glyph is stretched by so that it still meets the next row. Not
    /// `2 * lead`, which is a pixel short whenever the extra is odd.
    grow: i32,
    /// Pixels from the top of a cell down to the text baseline. Only images need
    /// it — a glyph is blitted at the cell origin — but an inline LaTeX preview
    /// is *positioned* against the baseline, which is what makes `$x_1$` hang
    /// below the line instead of floating over it.
    ascent: i32,
    /// Where the caret landed this frame, for the one surface that has to hang
    /// off point rather than off the frame: the in-buffer completion popup.
    ///
    /// **Recorded rather than recomputed**, and that is why it is a field and
    /// not a function. Point's pixel position is the output of the whole line
    /// loop — wrapping, folds, the window's zoom, an overlay's type scale, the
    /// gutter's width — and a second derivation of it would be a copy of that
    /// loop's arithmetic that drifts. A popup that disagreed with the caret
    /// about where point is would be worse than no popup, so it is drawn from
    /// the same numbers the caret was.
    ///
    /// `None` until a pane draws a caret, which is every frame in a mode with no
    /// cursor and every frame that is not the focused one.
    caret: Option<Caret>,
}

/// The caret's rectangle in window coordinates, and the cell size it was drawn
/// in — [`Renderer::caret`].
#[derive(Clone, Copy)]
struct Caret {
    x: i32,
    y: i32,
    /// This pane's cell width and row height, which are the *window's* and not
    /// the renderer's: a zoomed split measures in bigger units, and a popup
    /// beside its caret has to measure in the same ones.
    cw: i32,
    row_h: i32,
}

/// Take the window down by hand, because nothing else will.
///
/// [`Renderer::new`] leaks its `TextureCreator` to get `Texture<'static>`, and
/// that handle holds an `Rc` on the renderer context, which holds one on the
/// window context. So dropping this struct drops neither: `SDL_DestroyRenderer`
/// and `SDL_DestroyWindow` never run, and a frame closed with the red button
/// vanishes from `editor.frames` while its window sits on screen, drawn by
/// nobody and routed to nothing. That is the whole of "close does nothing when a
/// second frame is open" — with one frame the close is an `SDL_QUIT` and the
/// process exits before anyone notices.
///
/// Textures first. Destroying a renderer invalidates every texture made from
/// it, and the caches below outlive this call by one field-drop each.
impl Drop for Renderer {
    fn drop(&mut self) {
        self.body.glyphs.clear();
        self.bold.glyphs.clear();
        self.faces.clear();
        self.images.clear();
        // Read before the renderer goes: `window()` walks through the context we
        // are about to free.
        let window = self.canvas.window().raw();
        let renderer = self.canvas.raw();
        // Safe to do once, precisely *because* of the leak: the `Rc`s that would
        // free these are in a `Box::leak` that never drops, so no destructor can
        // run behind us and double-free.
        unsafe {
            sdl3::sys::render::SDL_DestroyRenderer(renderer);
            sdl3::sys::video::SDL_DestroyWindow(window);
        }
    }
}

impl Renderer {
    /// The SDL render backend actually in use — `"metal"` on macOS, `"opengl"`
    /// or `"vulkan"` elsewhere.
    ///
    /// SDL3 has no "ask for acceleration" flag to check the result of: it picks
    /// the best driver it has and falls back to `"software"` only when there is
    /// nothing else. So this went from confirming a request to reporting what
    /// happened, which is the only thing it was ever read for.
    pub fn backend(&self) -> String {
        self.canvas.renderer_name.clone()
    }

    /// `sdl` is created (and the event pump owned) by the app.
    pub fn new(sdl: &sdl3::Sdl, title: &str, width: u32, height: u32) -> anyhow::Result<Self> {
        let video = sdl.video().map_err(|e| anyhow::anyhow!("SDL video init: {e}"))?;
        let window = video
            .window(title, width, height)
            .position_centered()
            .resizable()
            .high_pixel_density()
            .build()?;
        // `into_canvas` in SDL3 is infallible-by-panic; the fallible spelling is
        // what keeps the `?` this function is built on.
        let mut canvas = sdl3::render::create_renderer(window, None)?;
        // **Vsync is off by default in SDL3** and is no longer part of creating
        // the renderer. Without this the editor spins at unbounded frame rate
        // and `present` stops pacing the loop — see the note on `present`, which
        // is only true because of this line.
        if !unsafe { sdl3::sys::render::SDL_SetRenderVSync(canvas.raw(), 1) } {
            // Not fatal: a display or driver that refuses vsync still draws.
            // The loop's own timeout keeps it from becoming a busy spin.
            eprintln!("zemacs: vsync unavailable, falling back to the frame timer");
        }
        canvas.set_blend_mode(BlendMode::Blend);

        let textures: &'static TextureCreator<WindowContext> =
            Box::leak(Box::new(canvas.texture_creator()));

        let font_path = find_font()?;
        let prose_path = find_prose_font()?;
        let symbol_paths = find_symbol_fonts();
        // Matches `Settings::default().font_size`; `sync` fixes it up on frame one.
        let point_size = scale_point_size(18.0, dpi_scale(&canvas));
        let body = open_face(&font_path, FaceKey::body(point_size, false))?;
        let bold = open_face(&font_path, FaceKey::body(point_size, true))?;
        let (cell_w, line_h) = metrics(&body.font);

        let ascent = body.font.ascent();

        Ok(Self {
            canvas,
            textures,
            body,
            bold,
            faces: HashMap::new(),
            symbols: HashMap::new(),
            images: HashMap::new(),
            corners: HashMap::new(),
            scenes: None,
            font_path,
            prose_path,
            symbol_paths,
            point_size,
            drawn: FNV_SEED,
            shown: None, // nothing on screen yet, so frame one always presents
            draws: 0,
            cell_w,
            line_h,
            line_pct: 100,
            lead: 0,
            grow: 0,
            ascent,
            caret: None,
        })
    }

    /// Re-open the font when `settings.font_size` or `settings.font_path`
    /// changes, or the window moves to a display with a different scale factor.
    /// Resizes need no work: the canvas tracks the window, so this is a no-op
    /// for them.
    ///
    /// A font that will not open leaves the one on screen alone and reports the
    /// path, rather than propagating: `sync` runs at the top of every frame, so
    /// returning `Err` here would take the editor down over a typo in a picker.
    /// Refusing in place is also what makes the font preview safe to hold a key
    /// down through — a file in one of the font directories that SDL_ttf cannot
    /// parse is a candidate you scroll past, not the end of the session.
    pub fn sync(&mut self, editor: &Editor) -> anyhow::Result<()> {
        let want = scale_point_size(editor.settings.font_size, dpi_scale(&self.canvas));
        let path = match editor.settings.font_path.as_deref() {
            Some(p) => PathBuf::from(p),
            None => find_font()?,
        };
        let pct = editor.settings.line_spacing;
        if want == self.point_size && path == self.font_path && pct == self.line_pct {
            return Ok(());
        }
        // Both faces before either is installed: a family with a regular but no
        // bold would otherwise leave the two fields set from different fonts.
        let opened = open_face(&path, FaceKey::body(want, false))
            .and_then(|body| Ok((body, open_face(&path, FaceKey::body(want, true))?)));
        let (body, bold) = match opened {
            Ok(pair) => pair,
            Err(e) => {
                // Remembered as the current path anyway, so this complains once
                // rather than on all sixty frames a second.
                self.font_path = path.clone();
                eprintln!("zemacs: cannot open font {}: {e}", path.display());
                return Ok(());
            }
        };
        // Replaced whole rather than re-opened and then emptied: a `Face` is a
        // font *and* the textures rasterised out of it, so handing the field a
        // new one is what throws the stale glyphs away. That is the invariant
        // written on [`Face`], spent here.
        self.body = body;
        self.bold = bold;
        self.font_path = path;
        self.point_size = want;
        // The scaled faces are stale doubly: their *point sizes* were derived
        // from the old one, so both the fonts and their glyphs are wrong. A
        // family change invalidates them for the plainer reason.
        self.faces.clear();
        // The symbol chain goes with them, and only for the first of those two
        // reasons: the *files* are unaffected by which font the editor is set
        // in, but every face in here is open at a point size derived from the
        // old body size, and a glyph rasterised at it is the wrong number of
        // pixels. This is also what keeps the map's bound honest — see the
        // field, whose "between two clears" is this line.
        self.symbols.clear();
        let (cell_w, natural) = metrics(&self.body.font);
        self.cell_w = cell_w;
        // The row grows and most glyphs do not, which is what centres text in
        // it. Box drawing and block elements are the exception, stretched over
        // the extra in `draw_glyph` — otherwise a TUI's borders stop joining
        // past 100 and every frame in a terminal looks dashed.
        self.line_pct = pct;
        self.line_h = (natural * pct / 100).max(1);
        self.grow = (self.line_h - natural).max(0);
        self.lead = self.grow / 2;
        self.ascent = self.body.font.ascent() + self.lead;
        // Images are rasterised to match the *text*, so a font change makes
        // every one of them the wrong size — but they are core's, produced by
        // whoever asked for them, so this only drops the uploads. The next
        // preview renders at the new size and the stale entries are unreachable.
        self.images.clear();
        Ok(())
    }

    /// This frame's window, for the one thing SDL3 made per-window that the app
    /// still decides: text input. Handing the window out beats handing the
    /// *policy* in — the app knows which mode is current, and this crate would
    /// have to be told about modes to do it here.
    pub fn window(&self) -> &sdl3::video::Window {
        self.canvas.window()
    }

    /// This window's SDL id, so the app can route events to the right frame.
    pub fn window_id(&self) -> u32 {
        self.canvas.window().id()
    }

    /// Name the OS window: the dock, the Window menu, ⌘`. Called every frame,
    /// so it goes through to the window server only when the name changes.
    pub fn set_title(&mut self, title: &str) {
        if self.canvas.window().title() != title {
            let _ = self.canvas.window_mut().set_title(title);
        }
    }

    /// The rectangle the window tree is laid out in — exactly what gets handed
    /// to [`zemacs_core::Frame::panes`], and what the app hit-tests dividers
    /// against. The whole drawable: every pane carries its own modeline, so
    /// nothing is reserved at frame level.
    pub fn content_area(&self) -> zemacs_core::Rect {
        // `output_size` only fails on a dead renderer, which is not something a
        // hit test can do anything about — an empty area yields no panes.
        let (w, h) = self.canvas.output_size().unwrap_or((0, 0));
        zemacs_core::Rect::new(0, 0, w as i32, h as i32)
    }

    /// An SDL mouse position (logical window coordinates) in the pixel space
    /// [`Renderer::content_area`] and the panes use.
    ///
    /// The canvas is `allow_highdpi`, so on a Retina display the drawable is
    /// twice the window and the two spaces are a factor of two apart. Skipping
    /// this puts every divider grab and pane click in the wrong half of the
    /// window.
    pub fn to_pixels(&self, x: i32, y: i32) -> (i32, i32) {
        scale_point(dpi_scale(&self.canvas), x, y)
    }

    /// Draw frame `frame_index` of the editor. Writes `viewport_lines` and
    /// `wrap_cols` back — per window, and on the editor from the focused pane —
    /// because only the renderer knows how many lines actually fit or how many
    /// cells a line has before it wraps, and core needs both: one to clamp
    /// scrolling, the other so `j` and `k` can move by visual line.
    ///
    /// The app calls `Editor::sync_focused_window` first, so every window's
    /// `cursor`/`scroll` is live and no pane needs a special case.
    ///
    /// `terminals` is one live grid per terminal buffer on screen, and it is a
    /// *list* for the reason this used to be a single `Option<&Screen>` and
    /// should not have been: a terminal's colour is in the grid and not in the
    /// buffer text, so a pane given no grid falls through to the text path and
    /// draws the flattening — which is the same characters with every attribute
    /// already thrown away. One grid meant only the session with the keyboard
    /// had one, so a terminal beside the file you were editing, or either half
    /// of a two-terminal split, quietly turned grey.
    ///
    /// Drawing only — [`Renderer::present`] puts it on screen. They are separate
    /// because the canvas is vsynced, so `present` parks the thread for most of
    /// a frame, and the editor lock must not be held across that or every Lisp
    /// primitive would queue behind the display.
    pub fn render(
        &mut self,
        editor: &mut Editor,
        frame_index: usize,
        terminals: &[(BufferId, Screen)],
    ) -> anyhow::Result<()> {
        self.sync(editor)?; // cheap no-op; makes an app-side `sync` call optional
        // Before anything is drawn, and after `sync` has had its say about a font
        // change: a preview core has finished with must not keep its pixels in
        // VRAM for the rest of the session. See [`evict_images`].
        evict_images(&mut self.images, editor);
        // Start this frame's digest from the two things that move *every* glyph
        // rather than one of them: the size the font is open at, and the size of
        // the canvas they land on. A resize that happens to leave the same
        // characters at the same coordinates is otherwise indistinguishable.
        let (out_w, out_h) = self.canvas.output_size().unwrap_or((0, 0));
        self.drawn = FNV_SEED;
        self.draws = 0;
        // Per frame, not per session: a caret from the frame before is a caret
        // for a scroll position and a window layout that no longer exist.
        self.caret = None;
        self.mark([
            TAG_FRAME,
            pack(out_w as i32, out_h as i32),
            u64::from(self.point_size),
            frame_index as u64,
        ]);
        // The one thing core cannot work out for itself: how big the em really
        // is once the display's scale factor is in. Parked here rather than
        // asked for, exactly as `viewport_lines` is, and read by the LaTeX
        // primitive so a preview is the size of the text it sits in.
        editor.font_px = f32::from(self.point_size);

        let area = area_of(self.content_area());
        let status_h = modeline_h(self.line_h, &editor.settings);
        let focused = frame_index == editor.focus_frame;

        let bg = editor.settings.background;
        self.canvas.set_draw_color(rgb(bg));
        self.canvas.clear();
        self.mark([TAG_CLEAR, 0, 0, bits(rgb(bg))]);
        self.draws += 1;

        // Layout once, then two passes: the first needs `&mut editor` to park
        // the row counts, the second only `&`.
        let Some(frame) = editor.frames.get(frame_index) else {
            return Ok(());
        };
        let current = frame.current;
        let panes = frame.panes(area_rect(area));
        let dividers = frame.dividers(area_rect(area));

        for p in &panes {
            let pane = area_of(p.rect);
            // This pane's own body size. A window's `zoom` multiplies the
            // editor's font size for *this* pane and no other, so the cell and
            // the row below are the units this window works in — and every
            // number handed back to core has to be in them, or `j` and the
            // click map would answer for a pane nobody is looking at.
            //
            // 100 for every unzoomed window, where `scaled` is the identity and
            // all of this is exactly what it was.
            let zoom = editor.frames[frame_index]
                .window(p.window)
                .map_or(100, |w| w.zoom.max(100));
            let (cell_w, line_h) = (scaled(self.cell_w, zoom), scaled(self.line_h, zoom));
            let rows = doc_lines(pane, status_h, line_h);
            // Wrapping breaks the one-row-per-line assumption this used to be a
            // division by, so the lines have to be laid out to be counted.
            let laid_out = editor.frames[frame_index]
                .window(p.window)
                .map(|w| (w.buffer, w.scroll))
                .and_then(|(id, scroll)| {
                    let buf = editor.buffer_by_id(id)?;
                    let set = &editor.settings;
                    let doc = doc_rect(pane, status_h, measure_px(buf, set, cell_w));
                    let text_w = doc.w - gutter_w(buf, set, cell_w);
                    let cols = visible_cols(text_w, cell_w);
                    // The same `Metrics` the draw pass builds for this pane, so
                    // the count and the drawing spend rows on the same lines.
                    let m = Metrics { editor, cell_w, line_h, ascent: self.ascent };
                    Some((visible_lines(m, buf, scroll, rows, text_w, set), cols))
                });
            // `cols` goes back too, and it is not decoration: `j` and `k` move
            // by *visual* line, and where a visual line breaks is this number.
            // Core has no other way to learn it — the width of a cell is a font
            // fact and the gutter's width is a layout one.
            //
            // ponytail: it is the *body* line's column count. A line an overlay
            // has scaled or given a prefix to breaks earlier than this says, so
            // `j` over a wrapped heading steps by the wrong visual line. Ceiling:
            // a heading long enough to wrap, which a heading rarely is. Upgrade
            // path is the one core already needs for the same reason — see the
            // note on `visible_lines` in the draw loop — handing core the overlay
            // list so it can lay a line out the way the renderer does.
            let (lines, cols) = laid_out.unwrap_or((rows, 0));
            if let Some(w) = editor.frames[frame_index].window_mut(p.window) {
                w.viewport_lines = lines;
                w.wrap_cols = cols;
            }
            // Core clamps scrolling against this one, and it belongs to
            // whichever window is being typed into.
            if focused && p.window == current {
                editor.viewport_lines = lines;
                editor.wrap_cols = cols;
                // The box `scene_viewport` lays a scene out in, for the same pane.
                let doc = doc_rect(pane, status_h, 0);
                editor.viewport_px = (doc.w, doc.h);
            }
        }

        let editor = &*editor;
        for p in &panes {
            let pane = area_of(p.rect);
            if pane.w <= 0 || pane.h <= 0 {
                continue; // a frame dragged to nothing; SDL dislikes empty clips
            }
            let Some(win) = editor.frames[frame_index].window(p.window) else {
                continue;
            };
            let Some(buf) = editor.buffer_by_id(win.buffer) else {
                continue;
            };
            let active = focused && p.window == current;
            // Everything inside a pane is clipped to it, so a long line, a
            // selection or an overhanging glyph cannot paint into its
            // neighbour. Cheaper than teaching every primitive about the pane.
            self.set_clip(pane);
            // A scene is asked for; a buffer's *kind* is merely what it is. So
            // the page wins over both special-cased renderers below, and the
            // dashboard in particular: it is the one buffer live at startup, so
            // a config that installs a page from `init.lisp` installs it there,
            // and matching on kind first meant that page was stored and silently
            // never drawn. A scene on a terminal is the same argument — you
            // asked for it over the grid.
            if let Some(scene) = &buf.scene {
                self.draw_pane_scene(editor, scene, doc_rect(pane, status_h, 0));
            } else {
                // This pane's *own* grid, by buffer id — not "the" terminal.
                let grid = terminals
                    .iter()
                    .find(|(id, _)| *id == buf.id)
                    .map(|(_, screen)| screen);
                match (buf.kind, grid) {
                    // Neither of these takes the measure. The dashboard centres
                    // its own art in whatever it is given, and a terminal's
                    // width is a fact the child process has already been told —
                    // narrowing either would be the setting reaching past the
                    // documents it is about.
                    (BufferKind::Dashboard, _) => {
                        self.draw_dashboard(editor, doc_rect(pane, status_h, 0))
                    }
                    // A terminal is drawn from its live grid rather than from
                    // the rope, because per-cell colour and the block cursor are
                    // both gone by the time the grid has been flattened into
                    // text. The rope is still what the buffer switcher reads.
                    (BufferKind::Terminal, Some(screen)) => {
                        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
                        self.draw_terminal(screen, doc_rect(pane, status_h, 0), rgb(bg), rgb(fg));
                    }
                    _ => self.draw_document(editor, buf, win, pane, status_h, active),
                }
            }
            self.draw_modeline(editor, buf, modeline_rect(pane, status_h), active);
            self.clear_clip();
        }

        let div_c = rgb(divider_shade(editor));
        for d in &dividers {
            // A hairline down the middle of the strip rather than the strip
            // itself: `d.rect` is sized to be *grabbed*, and a seam that wide
            // reads as a second bar beside the modeline.
            let r = area_of(d.rect);
            if r.w < r.h {
                self.fill(r.x + r.w / 2, r.y, 1, r.h, div_c);
            } else {
                self.fill(r.x, r.y + r.h / 2, r.w, 1, div_c);
            }
        }

        // Ace labels: one big letter per pane, drawn over everything so it is
        // readable whatever is underneath. Only on the focused frame, since
        // that is the one whose next keystroke will pick.
        if focused {
            if let Some(labels) = &editor.ace {
                let bg = rgb(editor.theme.color(HlKind::Keyword, editor.settings.foreground));
                let fg = rgb(editor.settings.background);
                for pane in &panes {
                    let Some((label, _)) = labels.iter().find(|(_, id)| *id == pane.window) else {
                        continue;
                    };
                    let r = area_of(pane.rect);
                    let (w, h) = (self.cell_w * 3, self.line_h + PADV * 2);
                    let (x, y) = (r.x + r.w / 2 - w / 2, r.y + r.h / 2 - h / 2);
                    self.fill(x, y, w, h, bg);
                    self.draw_str(
                        &label.to_string(),
                        x + self.cell_w,
                        y + PADV,
                        fg,
                    );
                }
            }
        }

        // The prompt and its popup belong to the editor, not to a pane, so they
        // are drawn once over everything — and only on the frame that owns the
        // keyboard, or every open frame would show the same M-x box.
        if focused {
            // Under everything else here: it is the one surface that stays up
            // while you work, so whatever you summon next lands on top of it.
            self.draw_notice(editor, area.w, area.h, status_h);
            self.draw_which_key(editor, area.w, area.h, status_h);
            // corfu, between the two: over the document (it floats), under the
            // minibuffer's box (which is modal and dims everything anyway).
            self.draw_completion_at_point(editor, area.w, area.h, status_h);
            self.draw_completion(editor, area.w, area.h, status_h);
            // Last, and therefore on top of all of them: a menu the pointer
            // opened is the most recent thing you asked for.
            self.draw_context_menu(editor, area.w, area.h);
        }
        // ...and the hover box is outside that block, because it is the one
        // surface here that belongs to a frame the keyboard is *not* in: pointing
        // at a window does not focus it, so a mark hovered in a second frame has
        // to draw in that second frame. `Tooltip::frame` is what says which.
        self.draw_tooltip(editor, frame_index, area.w, area.h);

        Ok(())
    }

    /// Put the drawn frame on screen. Blocks until the next vertical blank, so
    /// this is what paces the main loop — and why the caller drops the editor
    /// lock before getting here.
    pub fn present(&mut self) {
        self.canvas.present();
        self.shown = Some(self.drawn);
    }

    /// The window's current pixels, written to `path` as a PNG.
    ///
    /// **This presents.** Do not call [`Renderer::present`] first — call this
    /// *instead* of it, on the frame you want a picture of. `read_pixels` reads
    /// the backbuffer, and a present is a swap: afterwards the buffer holding
    /// the frame you just showed is not the one you can read. What you get back
    /// is whatever the driver left in the new backbuffer — the frame before
    /// last on a double-buffered GL context, undefined on Metal, and on a
    /// tiling compositor often a clear colour. So the read happens here, before
    /// the swap, and the swap happens here too: the file and the screen come
    /// from the same buffer by construction rather than by the caller getting
    /// two calls in the right order.
    ///
    /// Alpha is dropped. The backbuffer's alpha channel is whatever the last
    /// `set_draw_color` left, not coverage, and a screenshot saved with it
    /// opens as a transparent rectangle in every viewer that honours it.
    ///
    /// Verified headless: under `SDL_VIDEODRIVER=dummy` the only render backend
    /// SDL will build is `"software"`, whose target is an ordinary memory
    /// surface — so the readback is the real frame, exact to the byte, and this
    /// is a working screenshot with no display attached. An accelerated backend
    /// that will not read back errors out naming itself, so a parent process
    /// gets a reason instead of a black rectangle it cannot distinguish from a
    /// hung editor.
    pub fn save_png(&mut self, path: &std::path::Path) -> anyhow::Result<()> {
        // `read_pixels` flushes the command list on its way in, so this sees the
        // frame `render` queued even though nothing has touched the GPU yet.
        let shot = self.canvas.read_pixels(None).map_err(|e| {
            anyhow::anyhow!(
                "the {} backend refused a pixel readback ({e}); \
                 screenshot the window some other way",
                self.backend()
            )
        })?;
        // RGB24 is memory order R,G,B on every endianness — which is PNG's row
        // format, so the convert is the whole of the pixel work.
        let shot = shot
            .convert_format(PixelFormat::RGB24)
            .map_err(|e| anyhow::anyhow!("convert the readback to RGB: {e}"))?;
        let (w, h) = (shot.width(), shot.height());
        if w == 0 || h == 0 {
            anyhow::bail!(
                "the {} backend read back a {w}x{h} frame; there is nothing to save",
                self.backend()
            );
        }
        // Surface rows are padded to `pitch`; PNG rows are not.
        let row = w as usize * 3;
        let rgb = shot.with_lock(|px| {
            let pitch = shot.pitch() as usize;
            let mut out = Vec::with_capacity(row * h as usize);
            for y in 0..h as usize {
                out.extend_from_slice(&px[y * pitch..y * pitch + row]);
            }
            out
        });
        let file = std::io::BufWriter::new(std::fs::File::create(path)?);
        let mut enc = png::Encoder::new(file, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&rgb)?;
        self.present();
        Ok(())
    }

    /// Throw the frame just drawn away instead of putting it on screen.
    ///
    /// **The other half of [`Renderer::changed`], and not optional.** Nothing in
    /// `render` talks to the GPU: every `fill` and every glyph blit is appended
    /// to a command list inside SDL, and that list is drained only when the
    /// renderer is *flushed* — which `present` does on its way to the swap.
    /// Skipping the present therefore does not skip the work; it leaves it
    /// queued, and the next frame appends to the same list. Nothing ever drops
    /// it, so an editor sitting still and drawing frames it decides not to show
    /// grows by a whole frame's worth of commands per display frame.
    ///
    /// Measured before this existed, on an untouched window: 3 MB a second, a
    /// 96-byte command per glyph plus the vertex buffer they index — reallocated
    /// ever larger because SDL resets its high-water mark only on a flush. An
    /// idle hour was 11 GB.
    ///
    /// So the list is executed and dropped. That spends the GPU the frame we
    /// just decided nobody wanted, which is a real cost and exactly why this is
    /// not simply a `present`: what a present *also* does is block until the
    /// next vertical blank, and that blank is the 14 ms the skip exists to save.
    pub fn discard(&mut self) {
        // Safe in spite of the signature. `SDL_RenderFlush` takes the renderer
        // and answers a status; `sdl3` marks the entry points it added late as
        // `unsafe` rather than auditing them.
        unsafe { self.canvas.flush_renderer() };
    }

    /// Whether the frame [`Renderer::render`] just drew differs from the one on
    /// screen. False means `present` would block for a vertical blank to put up
    /// a picture identical to the one already there.
    ///
    /// Skipping the present leaves the window showing its last presented frame.
    /// That is not a bet on the back buffer surviving — we clear and redraw the
    /// whole canvas every frame, so nothing is ever *carried over* into a frame;
    /// it is only the front buffer standing still, which is what every
    /// event-driven GUI on every windowing system relies on. What it does assume
    /// is that a window needing repainting says so, hence [`Renderer::invalidate`].
    pub fn changed(&self) -> bool {
        self.shown != Some(self.drawn)
    }

    /// Force the next `present`, whatever was drawn. For when the system, rather
    /// than the editor, is the reason the window needs putting up again: exposed,
    /// resized, un-minimised, moved to another display.
    pub fn invalidate(&mut self) {
        self.shown = None;
    }

    /// Draw calls in the last rendered frame — roughly one per visible character.
    /// Instrumentation only; see the perf report in the app.
    pub fn draw_calls(&self) -> u32 {
        self.draws
    }

    // --- pointing ----------------------------------------------------------

    /// The window a click at `(x, y)` landed in, and the buffer offset under
    /// the pointer.
    ///
    /// The inverse of [`Renderer::draw_document`]'s row loop, and it has to
    /// live next to it: every step from a pixel to a character goes through a
    /// layout fact core cannot see. The gutter's width depends on the font;
    /// where a line breaks depends on the pane's width; a folded line occupies
    /// no row at all; a wrapped one occupies several; and a tab or a CJK glyph
    /// occupies several *cells* per character. Core knows none of that, which
    /// is why the event loop cannot do this arithmetic itself and why the
    /// answer comes back as an offset rather than as a (line, column).
    ///
    /// `None` when the click was on a divider, or in a pane showing something
    /// that is not buffer text — the dashboard and a terminal both draw rows
    /// that no rope position corresponds to.
    pub fn click_target(
        &self,
        editor: &Editor,
        frame_index: usize,
        x: i32,
        y: i32,
    ) -> Option<(zemacs_core::frame::WindowId, usize)> {
        let area = area_rect(area_of(self.content_area()));
        let status_h = modeline_h(self.line_h, &editor.settings);
        let frame = editor.frames.get(frame_index)?;
        let p = frame.panes(area).into_iter().find(|p| p.rect.contains(x, y))?;
        let win = frame.window(p.window)?;
        let buf = editor.buffer_by_id(win.buffer)?;
        if matches!(buf.kind, BufferKind::Dashboard | BufferKind::Terminal) {
            return None;
        }

        // In the pane's own units, not the editor's: a click has to land on the
        // character the eye is over, and in a zoomed window that character is
        // wider and taller than the body cell. Passing the unscaled metrics here
        // is the one way this could disagree with what was drawn, since the draw
        // loop and this function are otherwise the same arithmetic twice.
        let zoom = win.zoom.max(100);
        let m = Metrics {
            editor,
            cell_w: scaled(self.cell_w, zoom),
            line_h: scaled(self.line_h, zoom),
            ascent: self.ascent,
        };
        let at = offset_at(m, buf, win, &editor.settings, area_of(p.rect), status_h, x, y);
        Some((p.window, at))
    }

    /// Buffer lines worth `rows` display rows, up (`rows < 0`) or down from the
    /// pane's current scroll. `None` when the pointer is over no pane.
    ///
    /// The wheel's whole problem, and it is an org one: `Editor::scroll` counts
    /// *buffer* lines and a wrapped paragraph is one of those and eight rows on
    /// screen. So a notch that meant three rows in a code file threw three
    /// paragraphs past you in prose — the one mode that wraps by default — and
    /// the same is true of a scaled heading and of a display equation, which
    /// each own more rows than they have lines.
    ///
    /// Never zero: a notch that moved nothing would make the wheel dead against
    /// a single line taller than the step, which is exactly a big equation.
    ///
    /// The honest fix is a scroll position that is a row rather than a line, and
    /// it is a change to every clamp in core. ponytail: this converts at the one
    /// place a notch enters instead, so `scroll` stays a line everywhere and the
    /// *gesture* is in rows. The ceiling is a line taller than one notch — the
    /// wheel steps over it whole rather than through it. Upgrade path is
    /// `(line, row)` in `Editor::scroll`.
    pub fn scroll_step(
        &self,
        editor: &Editor,
        frame_index: usize,
        x: i32,
        y: i32,
        rows: i32,
    ) -> Option<i32> {
        let area = area_rect(area_of(self.content_area()));
        let status_h = modeline_h(self.line_h, &editor.settings);
        let frame = editor.frames.get(frame_index)?;
        let p = frame.panes(area).into_iter().find(|p| p.rect.contains(x, y))?;
        let win = frame.window(p.window)?;
        let buf = editor.buffer_by_id(win.buffer)?;
        let set = &editor.settings;
        let wrap = zemacs_core::wraps(buf, set);
        // Nothing on this line can own more than one row, so a notch is already
        // its own answer. The same fast path `visible_lines` takes, and for the
        // same reason: this runs per wheel event.
        if !wrap && !buf.overlays().iter().any(reshapes_lines) {
            return Some(rows);
        }
        // The pane's own units, as in `click_target`: a zoomed window has taller
        // rows, so a notch crosses fewer lines in it.
        let zoom = win.zoom.max(100);
        let m = Metrics {
            editor,
            cell_w: scaled(self.cell_w, zoom),
            line_h: scaled(self.line_h, zoom),
            ascent: self.ascent,
        };
        let pane = area_of(p.rect);
        let doc = doc_rect(pane, status_h, measure_px(buf, set, m.cell_w));
        let text_w = doc.w - gutter_w(buf, set, m.cell_w);
        let rows_of = |l| line_rows(m, buf, l, text_w, wrap, set.tab_width);
        Some(scroll_lines_for_rows(rows_of, win.scroll, buf.len_lines(), rows))
    }

    /// The modeline segment under the pointer: which pane's, the template it was
    /// drawn from, and the text it expanded to. `None` when the pointer is not
    /// on a modeline, or is on a bare stretch of one.
    ///
    /// The template is the identity and the text is the payload, which is what
    /// makes this answerable in Lisp at all: `●` and `◈` are two glyphs a config
    /// chose, and the strip is a list of `%`-code templates a config wrote, so
    /// the only stable name for "the unsaved-changes segment" is `" %+"` itself.
    /// Same division of labour as [`Renderer::click_target`] and the scene's hit
    /// test — the gesture is the renderer's, what it *means* is the image's.
    ///
    /// The geometry is [`Renderer::draw_modeline`]'s, spelled a second time, and
    /// the two must not drift: the strip is laid out in cells from `inset`, the
    /// right-hand group is placed from the far edge inwards and dropped whole
    /// when the pane is too narrow to hold it beside the left one. What is
    /// deliberately *not* repeated is the truncation — a segment cut short still
    /// belongs to its template, and clipping it here would make the last
    /// segment on a narrow pane unclickable rather than short.
    ///
    /// `None` while a prompt is open: it replaces the whole strip, so there are
    /// no segments under the pointer to name.
    pub fn modeline_click(
        &self,
        editor: &Editor,
        frame_index: usize,
        x: i32,
        y: i32,
    ) -> Option<(zemacs_core::frame::WindowId, String, String)> {
        let area = area_rect(area_of(self.content_area()));
        let status_h = modeline_h(self.line_h, &editor.settings);
        let frame = editor.frames.get(frame_index)?;
        let p = frame.panes(area).into_iter().find(|p| p.rect.contains(x, y))?;
        let rect = modeline_rect(area_of(p.rect), status_h);
        if y < rect.y || y >= rect.y + rect.h {
            return None;
        }
        let win = frame.window(p.window)?;
        let buf = editor.buffer_by_id(win.buffer)?;
        let active = frame_index == editor.focus_frame && p.window == frame.current;
        if active && editor.prompt.is_some() {
            return None;
        }

        let inset = bevel_width(rect, relief(&editor.settings)) + PAD;
        let cols = ((rect.w - 2 * inset).max(0) / self.cell_w) as usize;
        let (left, right) = zemacs_core::modeline::drawn(editor, buf, active);
        // Which cell of the strip, counting from the first drawable column.
        let col = ((x - rect.x - inset) / self.cell_w.max(1)).max(0) as usize;
        let (template, text) = modeline_segment_at(&left, &right, cols, col)?;
        Some((p.window, template.to_string(), text))
    }

    /// The gutter row under the pointer: which pane's, and which **visual row**
    /// of it. `None` when the pointer is not over a gutter at all.
    ///
    /// Three ways to be over nothing, and the third is the one worth stating:
    /// outside every pane; outside the gutter's own columns; or in a buffer that
    /// draws no gutter at all — a dashboard, a terminal, anything
    /// `set-no-gutter-modes` covers. There is no margin there to hover, so there
    /// is honestly no answer, and a mark could not have been drawn there either.
    /// That last part is the design and not a coincidence: this asks the same
    /// [`gutter_w`] the draw loop asks before it paints an [`Overlay::gutter`],
    /// so "there is a mark here" and "there is something to hover here" cannot
    /// come apart — including in a buffer whose config turns the gutter on when
    /// you did not expect it to.
    ///
    /// **Deliberately not the buffer line**, which is what every caller actually
    /// wants. Finding the line means walking the visible lines through folds,
    /// wraps and image rows — [`offset_at`], which [`Renderer::click_target`]
    /// already does — and this question is asked on *every pixel* of pointer
    /// movement. A row is the unit a gutter mark is drawn in, so a caller caches
    /// its answer against this and pays for the walk once per row crossed rather
    /// than once per pixel. What is left per pixel is finding the pane, one
    /// compare against the gutter's right edge and one division.
    ///
    /// The strip is the gutter's columns plus the [`PAD`] of air immediately left
    /// of them, which in an ordinary pane is everything from its edge. It is
    /// deliberately *not* everything left of the text: a buffer with a
    /// `text-width` is centred, so its left margin can be a third of the window,
    /// and treating all of that as gutter would pop a box for a pointer resting
    /// nowhere near a mark. [`offset_at`] is more generous — it clamps `want_x`
    /// at zero, so a click out there lands on column zero — and that generosity
    /// is right for a gesture you aimed and wrong for one you did not.
    pub fn gutter_row(
        &self,
        editor: &Editor,
        frame_index: usize,
        x: i32,
        y: i32,
    ) -> Option<(zemacs_core::frame::WindowId, usize)> {
        let area = area_rect(area_of(self.content_area()));
        let status_h = modeline_h(self.line_h, &editor.settings);
        let frame = editor.frames.get(frame_index)?;
        let p = frame.panes(area).into_iter().find(|p| p.rect.contains(x, y))?;
        let win = frame.window(p.window)?;
        let buf = editor.buffer_by_id(win.buffer)?;

        // The pane's own units, for `click_target`'s reason: a zoomed window
        // measures its gutter in wider cells and its rows in taller ones, and an
        // answer in the body's units would drift a row further off the further
        // down the pane you point.
        let zoom = win.zoom.max(100);
        let (cell_w, line_h) = (scaled(self.cell_w, zoom), scaled(self.line_h, zoom));
        let pane = area_of(p.rect);
        let doc = doc_rect(pane, status_h, measure_px(buf, &editor.settings, cell_w));
        let gutter = gutter_w(buf, &editor.settings, cell_w);
        if gutter == 0 || x < doc.x - PAD || x >= doc.x + gutter {
            return None;
        }
        let row = ((y - doc.y) / line_h.max(1)) as usize;
        (y >= doc.y && row < doc_lines(pane, status_h, line_h)).then_some((p.window, row))
    }

    /// The grid a terminal pane can actually show, in cells, for a child that
    /// has to be told how big its window is.
    ///
    /// Here for the same reason [`Renderer::click_target`] is: the draw loop
    /// lays the child's rows out inside [`doc_rect`] and stops at the first one
    /// that would cross an edge, so a second opinion about how many fit is not
    /// a rounding difference — it is invisible. The child believes in rows that
    /// are never drawn, and whatever it puts on the last one, which is the
    /// prompt and the line you just typed, is simply not on the screen.
    ///
    /// What this replaces was `pane.h / line_h - 1`: one text row for the
    /// modeline, and nothing for anything else. It was short by two insets that
    /// have always been there — [`modeline_h`] is a row *plus* its padding and
    /// two reliefs, and `doc_rect` insets by `PAD` besides — and both are
    /// settings, so the error grew whenever the modeline did. The same was true
    /// across: columns were measured on the pane's full width while the glyphs
    /// were drawn inside a `PAD` on either side, so the last column went the
    /// same way as the last row.
    pub fn terminal_grid(&self, set: &Settings, pane: zemacs_core::Rect) -> (usize, usize) {
        terminal_grid(self.cell_w, self.line_h, set, area_of(pane))
    }

    // --- document ---------------------------------------------------------

    /// One pane's buffer. `win` carries the cursor and scroll — the focused
    /// window's are copied onto it before the frame, so this never reads
    /// `editor.buffer.cursor`.
    ///
    /// Two nested loops: buffer lines down the pane, and the display rows each
    /// of them occupies. Truncation is the degenerate case of wrapping — the
    /// first row only, plus a marker — so both modes walk the same code and
    /// there is one place where a cell can be placed outside the pane.
    fn draw_document(
        &mut self,
        editor: &Editor,
        buf: &Buffer,
        win: &Window,
        pane: Area,
        status_h: i32,
        active: bool,
    ) {
        let set = &editor.settings;
        let (bg, fg) = (set.background, set.foreground);
        // This pane's body size — see the note in the pane loop. `scaled` is the
        // identity at 100, which is every window nobody has zoomed, so an
        // unzoomed pane measures in exactly the numbers it always did.
        let zoom = win.zoom.max(100);
        let (cell_w, line_h) = (scaled(self.cell_w, zoom), scaled(self.line_h, zoom));
        // This pane's units plus the image store, in the shape the three
        // counting functions take them — the same values they are handed by
        // `render` and `click_target`, so all four spend rows identically.
        let metrics = Metrics { editor, cell_w, line_h, ascent: self.ascent };
        let doc = doc_rect(pane, status_h, measure_px(buf, set, cell_w));
        let (cur_line, cur_col) = line_col(buf, win.cursor);
        // The selection and the highlight spans both describe `editor.buffer`
        // as the focused window sees it, and there is exactly one of each in
        // the editor — so no other pane may borrow them.
        // `selection_ranges`, not `selection`: a block selection is genuinely
        // several disjoint runs, and its bounding span would paint the middle
        // of every line it covers.
        let selection: Vec<(usize, usize)> = if active {
            editor.selection_ranges()
        } else {
            Vec::new()
        };
        // Search hits, for this pane's own window into its own buffer — *every*
        // pane, unlike the selection above, because a hit is a fact about the
        // text rather than about where the keyboard is, and a split showing the
        // same file should show the same matches.
        //
        // Asked for the rows this pane has rather than for the file: see
        // `Editor::search_hits`. `+ 1` because a wrapped line spends several
        // rows on one buffer line, so the last row's line is never past
        // `scroll + rows` and asking for one more costs a line and closes the
        // off-by-one at the bottom edge.
        let hits: Vec<(usize, usize)> = editor.search_hits(
            buf,
            win.scroll,
            win.scroll + doc_lines(pane, status_h, line_h) + 1,
        );
        // Every pane draws its own buffer's spans. Handing an empty slice to
        // anything but the live buffer is what used to make a split lose its
        // colours the moment focus moved.
        let spans: &[Span] = &buf.highlights;
        // ...and its own overlays, for the same reason. Empty on nearly every
        // buffer, and everything below early-outs on that, so a config that
        // never makes one pays a slice length per line.
        //
        // Priority, since two things now claim the same cell:
        //   1. an overlay's `face` / `background` beats the syntax highlight;
        //   2. among overlapping overlays the *most recently made* wins, and per
        //      attribute — one that sets only a background does not wipe an
        //      earlier one's foreground;
        //   3. the selection and the cursor beat both, because they are claims
        //      about the editor rather than about the text and must never be
        //      paintable over.
        let overlays: &[Overlay] = buf.overlays();
        let block_cursor = editor.mode != Mode::Insert;

        let digits = gutter_digits(buf);
        // The *same* question `gutter_w` answers, asked once and used twice.
        // Reading `set.line_numbers` here instead is what put an org buffer's
        // numbers on top of its own first three characters: the width came from
        // the buffer's answer and the ink came from the editor's.
        let numbered = gutter_on(buf, set);
        let gutter = gutter_w(buf, set, cell_w);
        let x0 = doc.x + gutter;
        // Pixels rather than columns, and that is the shape of the whole change
        // that let a line be typeset: how many columns a line has depends on how
        // big its type is and how far its prefix pushed it in, so the pane hands
        // down a width and each line divides it — see [`line_box`].
        let text_w = doc.w - gutter;
        let wrap = zemacs_core::wraps(buf, set);

        // Five shades of the ground and the body colour, and five faces that
        // override them. The ratios are what the renderer mixed before any of
        // these faces existed, which is what makes them the right *fallback*
        // and not merely a plausible one: a theme that names none of them draws
        // exactly what it drew before, so eleven ported themes became
        // cursor-themeable without one of them being touched. See `HlKind`'s UI
        // faces for why they are optional and what `load-theme` does about it.
        let sel_bg = rgb(editor.theme.color(HlKind::Region, mix(bg, fg, 0.28)));
        // A shade of the *accent* rather than of the body colour, which is the
        // one fallback here that is not a grey: a search hit is the editor
        // answering a question you asked, and a theme that never named `match`
        // should still let you tell one from the selection at a glance.
        let hit_bg = rgb(editor.theme.color(HlKind::Match, mix(bg, accent(editor), 0.38)));
        let cur_bg = rgb(editor.theme.color(HlKind::CurrentLine, mix(bg, fg, 0.05)));
        let cursor_c = rgb(editor.theme.color(HlKind::Cursor, mix(bg, fg, 0.85)));
        let num_c = rgb(editor.theme.color(HlKind::LineNumber, mix(bg, fg, 0.35)));
        let num_cur_c = rgb(editor.theme.color(HlKind::LineNumberCurrent, mix(bg, fg, 0.7)));
        // The truncation marker is chrome, not a character in the file, so it
        // gets the accent hue rather than a shade of the text colour — dimmed,
        // so it does not out-shout the line it is annotating.
        let marker_c = rgb(mix(bg, accent(editor), 0.75));

        // Highlight spans are whole-buffer char offsets and sorted, so one
        // monotonic cursor walks them alongside the lines — no rescan per line.
        let mut si = 0usize;
        let rows = doc_lines(pane, status_h, line_h);
        // The cursor's *line* is all a relative number needs — `cur_line` above
        // — because the count is of buffer lines. Working out which display row
        // the cursor sits on used to be needed here and is not any more; see
        // `gutter_number`. Per window either way: each pane counts from its own
        // cursor, which is what makes an inactive split's gutter describe
        // itself rather than the focused pane.

        // `row` is a display row in the pane, `line` a buffer line: with
        // wrapping the two advance at different rates.
        let (mut row, mut line) = (0usize, win.scroll);
        while row < rows && line < buf.len_lines() {
            let start = buf.line_start(line);
            let len = buf.line_len(line);
            let end = start + len;

            // A folded line occupies no row at all — the one thing an overlay
            // could not do before, since every other payload replaces cells and
            // this makes them stop existing. `row` is deliberately not advanced:
            // the pane's rows are spent on lines that are drawn.
            //
            // The highlight cursor is *not* advanced past it either, and must
            // not be: `spans_for_line` only retires a span that ends before the
            // line it is asked about, so skipping here leaves the walk exactly
            // where the next drawn line needs it.
            if fold_hiding(overlays, start).is_some() {
                line += 1;
                continue;
            }

            let (next, runs) = spans_for_line(spans, si, start, end);
            si = next;

            let ov_runs = overlays_for_line(overlays, start, end);
            // What the overlays say about the *line*, resolved before its cells
            // because the cell width it decides is the unit everything below is
            // measured in. `pct` is the type size; 100 is the body, and on a
            // buffer with no typesetting overlays every derived quantity here
            // collapses to what it was before any of this existed.
            let style = line_style(overlays, start, end);
            let pct = style.scale.max(100);
            // What the glyphs are rasterised at: this line's own scale on top of
            // the window's, snapped back onto the closed step set both were
            // drawn from. Snapped rather than exact because the face cache's
            // bound *is* the number of distinct sizes that can exist — see
            // `MAX_FACES` — so a heading inside a zoomed pane is drawn at the
            // nearest step rather than at the exact product. At zoom 100, which
            // is every unzoomed pane, this is `pct` and nothing has moved.
            let draw_pct = scale_step((u32::from(pct) * u32::from(zoom) / 100) as u16);
            let lb = line_box(&style, text_w, cell_w);
            let lx0 = x0 + lb.indent;
            let row_h = lb.tall as i32 * line_h;
            // Where the type sits inside the block of rows it claimed: on the
            // bottom, so the slack is *above* the line. That is the right way up
            // for the case this exists for — a heading gets its air before it and
            // its body text tucked under it — and it is also the only placement
            // that cannot spill: the em box is `line_h * pct/100` tall and the
            // block is `ceil(pct/100)` rows of `line_h`.
            let drop = row_h - scaled(line_h, pct);
            let mut cells = expand_line(&buf.slice_string(start, end), set.tab_width);
            // `display` and an image both *replace* the cells they cover, which
            // is what makes wrapping, the cursor and the selection follow the
            // substitution instead of having to be told about it separately.
            //
            // An overlay reaching onto later lines substitutes on the first one
            // and blanks the rest: one image, then the empty rows its own source
            // lines have become.
            let mut images: Vec<(usize, zemacs_core::ImageId)> = Vec::new();
            // Rows this line must own whatever its text says — the one thing in
            // the renderer that makes a row's height variable. See `need` below.
            //
            // Asked of [`image_tall`] rather than accumulated in the loop below,
            // which is where it used to be: `line_rows`, `visible_lines` and
            // `offset_at` had no way to ask, so they counted a line's text rows
            // and the draw pass counted more. One function, four callers, and
            // they can no longer drift apart.
            let tall = image_tall(metrics, buf, line);
            if !ov_runs.is_empty() {
                // Images first, `display` strings after, and the order is the
                // rule rather than a tidy-up: [`substitute`] gives the earliest
                // start the range, and the sort below is stable, so an overlay
                // carrying both draws as an image — while one whose bitmap has
                // not been rasterised yet still falls back to its string.
                let mut subs: Vec<(usize, usize, String)> = Vec::new();
                for &(s, e, o) in &ov_runs {
                    let Some((id, img)) = o.image.and_then(|i| editor.image(i).map(|g| (i, g)))
                    else {
                        continue; // no bitmap: `display_subs` below has the say
                    };
                    if o.start < start {
                        // A continuation row of a multi-line fragment: blank,
                        // and no blit — the bitmap belongs to the first row.
                        subs.push((s, e, String::new()));
                        continue;
                    }
                    images.push((s, id));
                    subs.push((s, e, " ".repeat(image_cells(img.width, lb.cw))));
                }
                // The half core also computes, from the same list, so that the
                // cells `j` counted and the cells drawn here are the same cells.
                subs.extend(display_subs(
                    ov_runs.iter().map(|&(_, _, o)| o),
                    start,
                    end,
                ));
                if !subs.is_empty() {
                    subs.sort_by_key(|&(s, _, _)| s);
                    cells = substitute(&cells, &subs);
                    // The blit needs a *column*, and the substitution is what
                    // decided which one, so this cannot be worked out earlier.
                    for entry in &mut images {
                        entry.0 = visual_col(&cells, entry.0);
                    }
                }
            }

            // Selection as display-cell ranges, resolved once per line so the
            // row loop only has to clip. `end + 1` is the newline, kept as one
            // trailing cell so a linewise selection visibly swallows the break.
            let sel_cells: Vec<(usize, usize)> = selection
                .iter()
                .filter(|&&(s, e)| e > start && s <= end)
                .map(|&(s, e)| {
                    let b = e.min(end + 1) - start;
                    (
                        visual_col(&cells, s.max(start) - start),
                        if b > len { cells.len() + 1 } else { visual_col(&cells, b) },
                    )
                })
                .collect();
            // The same conversion for the search hits, and deliberately not the
            // same *clamp*: a hit ends where the text it matched ends, so there
            // is no newline to swallow and nothing that should reach the margin.
            let hit_cells: Vec<(usize, usize)> = hits
                .iter()
                .filter(|&&(s, e)| e > start && s < end)
                .map(|&(s, e)| {
                    (
                        visual_col(&cells, s.max(start) - start),
                        visual_col(&cells, e.min(end) - start),
                    )
                })
                .collect();

            // Rows this line wants. Three claims, resolved as a `max` on one
            // integer rather than a table: what its text needs at its own type
            // size, and never fewer than what an image on it needs.
            //
            // A *visual* row — one pass across the pane — is `lb.tall` display
            // rows, which is how a scaled line is taller without any fractional
            // row heights existing anywhere. `image_rows` established the shape
            // (a line may own several rows) and this reuses it rather than
            // teaching `doc_lines`, `line_rows`, `cursor_pane_row`, `scroll` and
            // `offset_at` about pixels.
            //
            // ponytail: a line taller than the rows left in the pane is cut at
            // the bottom edge, because `scroll` counts buffer lines and there is
            // no row to scroll to. Ceiling: a paragraph-length line, a full-page
            // equation, or a 2× heading, at the foot of a short pane. Upgrade
            // path: a scroll position of (line, row).
            //
            // `tall` is `image_tall`, which `line_rows` and `offset_at` now ask
            // too — so `need` here, the row count `scroll` clamps against and the
            // row a click lands on are the same arithmetic in three places
            // instead of one place and two approximations of it.
            //
            // ponytail: the *cells* an image reserves are still counted by the
            // renderer alone — `image_cells` above is a pixel width over a cell
            // width, and core's `Editor::line_cells` counts the fragment's source
            // text instead. Ceiling: `j` onto a line carrying an inline `$x_1$`
            // lands off by the difference. Rows were the half that mattered,
            // because rows are what `scroll` and a click are counted in; columns
            // want the cell width parked on the editor beside `wrap_cols`.
            // Where this line breaks, once, for every question below: the row
            // count, the cursor's row and column, and the range each row draws.
            // Truncation is the degenerate list — one row holding everything —
            // so the loop below needs no second shape for it.
            let breaks = if wrap {
                wrap_breaks(&cells, lb.cols)
            } else {
                vec![0]
            };
            let text_rows = breaks.len();
            let need = (text_rows * lb.tall).max(tall);
            let fits = need.min(rows - row);
            let shown_rows = drawn_rows(fits, lb.tall, text_rows);

            // Only the focused window of the focused frame gets a cursor: two
            // blocks on screen at once is two claims about where typing goes.
            let cursor_at = (active && line == cur_line).then(|| {
                cursor_pos(visual_col(&cells, cur_col), &breaks, cells.len(), lb.cols)
            });

            // ponytail: no horizontal scrolling. A truncated line gives up its
            // last column to the marker; the tail is simply not reachable.
            // Upgrade path: an `hscroll` alongside `scroll`.
            let marker = (!wrap)
                .then(|| truncation_marker(cells.len(), lb.cols))
                .flatten();
            // This line is the visible head of a fold, so it says so.
            let folds_here = fold_starts_in(overlays, start, end);

            let mut ri = 0usize;
            for (r, (rs, re)) in wrap_rows(&breaks, cells.len())
                .take(shown_rows)
                .enumerate()
            {
                let y = doc.y + (row + r * lb.tall) as i32 * line_h;
                // Where this row's *type* goes. Body text sits at the top of its
                // one row, as it always has, because `drop` is zero when nothing
                // scaled the line.
                let ty = y + drop;
                let cursor_col = cursor_at.and_then(|(cr, cc)| (cr == r).then_some(cc));
                // The marker replaces the last cell rather than following it:
                // drawn one column further right it would be the overflow it
                // exists to warn about.
                let shown = marker.unwrap_or(re - rs);

                // A band across the whole pane, and the point of it being a band
                // rather than a run of cell backgrounds: a source block drawn the
                // other way is a stripe as ragged as its own text. It replaces
                // the current-line stripe rather than sitting under it — both are
                // backgrounds, and the one a config asked for by name wins.
                match style.background {
                    Some(k) => {
                        let c = rgb(editor.theme.color(k, fg));
                        self.fill(pane.x, y, pane.w, row_h, c);
                    }
                    None if line == cur_line && selection.is_empty() => {
                        self.fill(pane.x, y, pane.w, row_h, cur_bg);
                    }
                    None => {}
                }
                // Overlay backgrounds go under the selection and the cursor: a
                // config painting a range must not be able to hide where the
                // editor thinks you are.
                for (col, &(_, src)) in cells[rs..rs + shown].iter().enumerate() {
                    if let (_, _, Some(c)) = overlay_face(&ov_runs, src, &editor.theme, fg) {
                        let x = lx0 + col as i32 * lb.cw;
                        self.fill(x, y, lb.cw, row_h, rgb(c));
                    }
                }
                // Search hits, under the selection and over an overlay's
                // background. Under the selection because the two mean
                // different things and only one of them is where you are: a
                // visual block over a run of matches has to stay legible as a
                // block. Over the overlay background for the reason the
                // selection is: a config painting a range must not be able to
                // hide what the editor is telling you about your own search.
                //
                // This is the face `HlKind::Match` was reserved for and left
                // undrawn — every shipped theme has named it since before
                // anything painted it.
                for &h in &hit_cells {
                    if let Some((a, b)) = row_span(h, rs, rs + lb.cols) {
                        let x = lx0 + a as i32 * lb.cw;
                        self.fill(x, y, (b - a) as i32 * lb.cw, row_h, hit_bg);
                    }
                }
                // Clipped to the pane's edge rather than to `re`, deliberately:
                // a linewise selection runs one cell past the line's last
                // character to swallow the newline, and on a row that word wrap
                // ended early the highlight should still reach the margin — a
                // selected paragraph with ragged right edges reads as several
                // selections.
                for &s in &sel_cells {
                    if let Some((a, b)) = row_span(s, rs, rs + lb.cols) {
                        let x = lx0 + a as i32 * lb.cw;
                        self.fill(x, y, (b - a) as i32 * lb.cw, row_h, sel_bg);
                    }
                }
                // The prefix, in the gap its own width opened. Every row of the
                // line gets it, continuation rows included — a quote bar with a
                // hole in it where a line wrapped is not a quote bar.
                if let Some((p, face)) = style.prefix {
                    let c = match face {
                        Some(k) => rgb(editor.theme.color(k, fg)),
                        None => rgb(fg),
                    };
                    self.draw_run(p, x0, ty, c, Cut::plain(draw_pct));
                }

                // An *absolute* number belongs to the buffer line, not to each
                // of the rows it occupies: repeating it down a wrapped line
                // would read as several lines, so continuation rows get a blank
                // gutter. A *relative* one is a fact about the row — it counts
                // screen lines, which is what `display-line-numbers-type
                // 'visual` means — so every row gets one. After the stripe,
                // which is painted across the gutter too.
                // A mark in the margin — a diagnostic's severity dot, and the
                // reason this is not a `line_prefix`: it takes no columns off the
                // line, so a marked line stays in column with its neighbours.
                //
                // The spare column `gutter_w` reserves between the numbers and
                // the text, which is exactly the one cell of air a mark wants and
                // is why nothing had to grow to fit this. First row only: the
                // mark is about the buffer line, the way an absolute number is.
                //
                // No gutter means no margin, so nothing is drawn rather than a
                // column of text being taken — see `Overlay::gutter`.
                if let (Some((g, face)), true) = (style.gutter, gutter > 0 && r == 0) {
                    // Brighter than a line number and dimmer than the text: it is
                    // chrome, but chrome you are meant to notice. A face on the
                    // overlay overrides, the way `line_prefix` takes its colour.
                    let c = match face {
                        Some(k) => rgb(editor.theme.color(k, fg)),
                        None => num_cur_c,
                    };
                    // Clamped to the one column there is. A longer mark would
                    // paint over the first characters of the line, which is
                    // precisely the bug this property exists to not have — and
                    // `…` says "it did not fit" rather than corrupting the code.
                    //
                    // Pane-sized like the numbers beside it, not line-sized: the
                    // gutter is chrome, and a mark next to a 1.5× heading is
                    // still a mark in the same column as every other one.
                    let x = doc.x + digits as i32 * cell_w;
                    self.draw_run(&truncate(g, 1), x, y, c, Cut::plain(scale_step(zoom)));
                }

                if numbered && r == 0 {
                    let c = if line == cur_line { num_cur_c } else { num_c };
                    let n = gutter_number(line, cur_line, set.relative_line_numbers);
                    // The *pane's* size, not the line's: the gutter is chrome
                    // and belongs to the window rather than to the heading it
                    // happens to be beside — so it follows a window's zoom and
                    // ignores an overlay's scale.
                    self.draw_run(
                        &format!("{n:>digits$}"),
                        doc.x,
                        y,
                        c,
                        Cut::plain(scale_step(zoom)),
                    );
                }

                if block_cursor {
                    if let Some(cc) = cursor_col {
                        let x = lx0 + cc as i32 * lb.cw;
                        // As wide as the character under it. A one-cell block on
                        // 漢 covers half a glyph and knocks out the whole of it,
                        // so the character under the cursor would vanish. A
                        // tab's cells are spaces, so this leaves tabs at one.
                        let w = cells.get(rs + cc).map_or(1, |&(c, _)| char_cells(c).max(1));
                        self.draw_cursor(x, y, w as i32 * lb.cw, row_h, pane, cursor_c);
                        self.caret = Some(Caret { x, y, cw: lb.cw, row_h });
                    }
                }

                for (col, &(ch, src)) in cells[rs..rs + shown].iter().enumerate() {
                    let x = lx0 + col as i32 * lb.cw;
                    while ri < runs.len() && runs[ri].1 <= src {
                        ri += 1;
                    }
                    let kind = match runs.get(ri) {
                        Some(&(s, _, k)) if s <= src => k,
                        _ => HlKind::Default,
                    };
                    // The face in force: an overlay's if one named a face, the
                    // parser's otherwise. Resolved *once* and then asked both
                    // questions, because a face is one thing — one that is
                    // purple and bold cannot take its hue from this entry of the
                    // theme and its weight from that one.
                    let (of, ofg, _) = overlay_face(&ov_runs, src, &editor.theme, fg);
                    let face = of.unwrap_or(kind);
                    let color = if block_cursor && cursor_col == Some(col) {
                        rgb(bg) // knocked out of the cursor block
                    } else {
                        rgb(ofg.unwrap_or_else(|| editor.theme.color(face, fg)))
                    };
                    // Weight and slant are per *cell*, unlike the size: they pick
                    // which face rasterises the glyph and change no metric, so
                    // `*bold*` really can be three bold characters in the middle
                    // of a body line while `scale` cannot.
                    //
                    // The theme's style for that face is the *bottom* of the same
                    // stack the overlays resolve on, rather than something OR'd
                    // in afterwards. So a bold face and a bold overlay agree
                    // instead of cancelling, and an overlay that says `normal`
                    // out loud can still straighten a face the theme bolded —
                    // which is what makes `Some(false)` different from `None`
                    // once there is anything underneath to be different from.
                    let (bold, italic) = overlay_emphasis(&ov_runs, src, editor.theme.style(face));
                    // Mono, and not a choice: this is the cell grid, where the
                    // cursor's column and the glyph's column are the same
                    // arithmetic. A proportional face here would put them in two
                    // different places on every line with a wide letter in it.
                    self.draw_glyph(
                        ch,
                        x,
                        ty,
                        color,
                        Cut { pct: draw_pct, bold, italic, family: Family::Mono },
                    );
                }
                // Images last of the text, over the blanks their substitution
                // reserved. One that started on an earlier display row is
                // skipped rather than clipped — a wrapped line's continuation
                // has no column for it.
                for &(vc, id) in &images {
                    if vc < rs || vc >= re {
                        continue;
                    }
                    let x = lx0 + (vc - rs) as i32 * lb.cw;
                    self.draw_image(editor, id, x, y);
                }
                if let Some(mc) = marker {
                    let c = if block_cursor && cursor_col == Some(mc) {
                        rgb(bg)
                    } else {
                        marker_c
                    };
                    let x = lx0 + mc as i32 * lb.cw;
                    self.draw_glyph(LineOverflow::MARKER, x, ty, c, Cut::plain(draw_pct));
                }
                // The fold indicator, one glyph past the head line's own text on
                // the last row it occupies, in the same accent-tinted shade the
                // truncation marker gets: both are the renderer admitting there
                // is more than it drew. ponytail: on a line that exactly fills
                // the pane it lands on the last column and covers a character,
                // which is the same trade the truncation marker already makes.
                if folds_here && r + 1 == shown_rows && lb.cols > 0 {
                    let col = shown.min(lb.cols - 1);
                    let x = lx0 + col as i32 * lb.cw;
                    self.draw_glyph(FOLD_MARKER, x, ty, marker_c, Cut::plain(draw_pct));
                }

                if !block_cursor {
                    if let Some(cc) = cursor_col {
                        let x = lx0 + cc as i32 * lb.cw;
                        self.draw_cursor(x, y, 2, row_h, pane, cursor_c);
                        // The bar cursor, which is Insert mode, which is the
                        // only mode the completion popup is ever up in — so of
                        // the two this is the one that matters. Both record it
                        // anyway: `caret` is "where point is", and answering
                        // that only in one mode would be a trap for the next
                        // surface that wants it.
                        self.caret = Some(Caret { x, y, cw: lb.cw, row_h });
                    }
                }
            }
            row += fits;
            line += 1;
        }
    }

    // --- dashboard --------------------------------------------------------

    /// The startup screen, centred in whichever pane holds the dashboard
    /// buffer — `doc` is that pane's text rectangle, not the window's.
    fn draw_dashboard(&mut self, editor: &Editor, doc: Area) {
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let accent = accent(editor);
        let banner_c = rgb(mix(bg, fg, 0.72));
        let head_c = rgb(editor.theme.color(HlKind::Keyword, fg));
        // Full foreground for a label, not a shade of it. The rows *are* the
        // interface, and a dimmed menu reads as a disabled one. Everything that
        // is dimmed here is dimmed because it is genuinely secondary: the key
        // hint you do not need yet, the footer you read once.
        let row_c = rgb(fg);
        let hint_c = rgb(mix(bg, fg, 0.40));
        let foot_c = rgb(mix(bg, fg, 0.45));
        let sel_bg = rgb(mix(bg, accent, 0.18));

        let logo = editor.dashboard.logo.and_then(|id| Some((id, editor.image(id)?)));
        let logo_rows = logo.map_or(0, |(_, im)| {
            (im.height as usize).div_ceil(self.line_h.max(1) as usize)
        });
        let fit = (doc.h / self.line_h.max(1)).max(0) as usize;
        let (rows, logo_rows) = dashboard_fit(editor.dashboard.rows(), logo_rows, fit);
        let logo = logo.filter(|_| logo_rows > 0);
        let logo_rows = logo_rows as i32;

        // The menu is laid out as a *block*: one left edge for every heading,
        // key and label, with the hints flush against one right edge. Centring
        // each row on its own width instead — which is what this used to do —
        // is what made the old screen look like a poem rather than a menu.
        let (key_w, body_w, hint_w) = menu_widths(&rows);
        let block_cols = body_w + hint_w;
        let x0 = doc.x + (visible_cols(doc.w, self.cell_w).saturating_sub(block_cols) / 2) as i32
            * self.cell_w;
        let label_x = x0 + key_w as i32 * self.cell_w;

        // The logo claims whole rows, so the block below it stays on the text
        // grid and the whole arrangement is still centred as one thing rather
        // than as a picture with a list under it.
        //
        // One blank row between the picture and the text, when there is one.
        let gap = if logo_rows > 0 { 1 } else { 0 };
        let total = (rows.len() as i32 + logo_rows + gap) * self.line_h;
        let y0 = doc.y + ((doc.h - total) / 2).max(0);

        if let Some((id, im)) = logo {
            let x = doc.x + (doc.w - im.width as i32) / 2;
            self.draw_image_at(id, im, x, y0);
        }
        let y0 = y0 + (logo_rows + gap) * self.line_h;
        let cols = visible_cols(doc.w, self.cell_w);

        for (i, row) in rows.iter().enumerate() {
            let y = y0 + i as i32 * self.line_h;
            if y + self.line_h > doc.y + doc.h {
                break;
            }
            match row {
                Dash::Blank => {}
                // Prose, centred on its own width — the one thing here that
                // should be ragged, because that is what centred prose is.
                Dash::Banner(text) => {
                    let x = doc.x + center_col(text, cols) as i32 * self.cell_w;
                    self.draw_str(text, x, y, banner_c);
                }
                Dash::Footer(text) => {
                    let x = doc.x + center_col(text, cols) as i32 * self.cell_w;
                    self.draw_str(text, x, y, foot_c);
                }
                // Bold, which is the whole job of a section title: it has to be
                // skippable, and a heading you have to read to identify as one
                // is not.
                Dash::Heading(text) => {
                    self.draw_weighted(text, x0, y, head_c, true);
                }
                Dash::Item {
                    key,
                    label,
                    hint,
                    selected,
                } => {
                    if *selected {
                        // A full-width bar across the block, not a box hugging
                        // the text: rows of different lengths otherwise give
                        // the selection a different shape on every row.
                        self.fill(
                            x0 - self.cell_w,
                            y,
                            (block_cols + 2) as i32 * self.cell_w,
                            self.line_h,
                            sel_bg,
                        );
                    }
                    // The key is the accent even unselected. It is the one part
                    // of the row that is an *instruction* rather than a name,
                    // and colouring it is what makes the column scannable.
                    let mut buf = [0u8; 4];
                    self.draw_str(key.encode_utf8(&mut buf), x0, y, rgb(accent));
                    let label_c = if *selected { rgb(accent) } else { row_c };
                    self.draw_weighted(label, label_x, y, label_c, *selected);
                    // Flush against the block's right edge, so the hints line
                    // up as a column whatever their individual lengths.
                    if !hint.is_empty() {
                        let x = x0
                            + (block_cols.saturating_sub(str_cells(hint))) as i32 * self.cell_w;
                        self.draw_str(hint, x, y, hint_c);
                    }
                }
            }
        }
    }

    /// A picture at an exact rectangle, for chrome rather than for a line of a
    /// document.
    ///
    /// [`Renderer::draw_image`] places by the *text baseline* — ascent, depth,
    /// the rows the line claimed — because an inline figure has to sit on the
    /// line it belongs to. The dashboard has no line to sit on, and passing it
    /// through that arithmetic would put the logo wherever a baseline would
    /// have been. Same cache, same texture lifetime; only the placement differs.
    fn draw_image_at(&mut self, id: ImageId, image: &Image, x: i32, y: i32) {
        self.blit_image(id, image, x, y, image.width, image.height);
    }

    // --- modeline ---------------------------------------------------------

    /// One window's modeline, drawn into `rect`.
    ///
    /// Takes its rectangle rather than deriving one from the window because
    /// Emacs draws a modeline per *window*, not per frame: this is called once
    /// per pane with the rect the layout hands it. `is_active` is the
    /// mode-line / mode-line-inactive distinction: only the window holding the
    /// cursor gets the bright face.
    ///
    /// The 3D look is Emacs's `:box` attribute, nothing cleverer: a lit edge
    /// along the top and left, a shadowed one along the bottom and right, over
    /// a background lighter than the buffer's. Two tones on opposite edges read
    /// as a light source above-left, which is the whole trick — see [`bevel`]
    /// for the sunken case.
    fn draw_modeline(&mut self, editor: &Editor, buf: &Buffer, rect: Area, is_active: bool) {
        let set = &editor.settings;
        let bg = modeline_bg(editor, is_active);
        let relief = relief(set);

        self.fill(rect.x, rect.y, rect.w, rect.h, rgb(bg));
        let (lit, dark) = (rgb(highlight_shade(bg)), rgb(shadow_shade(bg)));
        for (e, is_lit) in bevel(rect, relief) {
            self.fill(e.x, e.y, e.w, e.h, if is_lit { lit } else { dark });
        }

        // Text sits inside the box and centred in whatever height is left, so
        // changing the relief or the padding moves the whole label with it.
        let inset = bevel_width(rect, relief) + PAD;
        let x = rect.x + inset;
        let y = rect.y + ((rect.h - self.line_h) / 2).max(0);
        let cols = ((rect.w - 2 * inset).max(0) / self.cell_w) as usize;

        // A prompt takes over the active strip, so it gets full contrast and a
        // caret regardless of how dim an inactive modeline would otherwise be.
        // ponytail: it lands on the *focused* pane's modeline, which may be at
        // the top of the window while the popup grows from the bottom. Ceiling:
        // a split with the prompt open. Upgrade path: an echo area of its own,
        // reserved out of `content_area`.
        let prompting = is_active && editor.prompt.is_some();
        let color = rgb(if prompting {
            set.foreground
        } else {
            modeline_fg(editor, is_active)
        });
        // A prompt replaces the whole strip — what is being typed matters more
        // than where the cursor used to be.
        if prompting {
            let end = self.draw_str(&truncate(&editor.status_line(), cols), x, y, color);
            self.fill(end, y, 2, self.line_h, rgb(set.foreground));
            return;
        }

        // What a pane's modeline says. The active pane gets the editor's status
        // line — mode, position, messages, and the prompt while one is open. The
        // others get only their own buffer, because every other field in that
        // line describes the focused window and would be the same lie repeated
        // in every pane.
        // Inside the bevel, not over it: a pill that painted the full height
        // would cut the lit and shadowed edges wherever it fell, which is the
        // one place on the strip where a missing pixel row is obvious.
        let bw = bevel_width(rect, relief);
        let strip = Strip {
            ground: rgb(bg),
            y: rect.y + bw,
            h: (rect.h - 2 * bw).max(0),
        };

        let (left, right) = modeline::segments(editor, buf, is_active);
        // The right group is placed from the edge inwards, so the position and
        // the mode stay put as the file name and the status message change
        // length. Dropped whole rather than clipped when the pane is too narrow
        // to hold both: half a percentage is worse than none.
        let right_cols: usize = right.iter().map(|s| str_cells(&s.text)).sum();
        let left_budget = cols.saturating_sub(right_cols + 1);
        self.draw_segments(&left, x, y, left_budget, color, strip, editor);
        if right_cols + 1 <= cols {
            let rx = rect.x + rect.w - inset - right_cols as i32 * self.cell_w;
            self.draw_segments(&right, rx, y, right_cols, color, strip, editor);
        }
    }

    /// Draw modeline segments left to right, stopping at `cols`.
    ///
    /// `default` is the strip's own foreground; a segment naming a face takes
    /// that face's colour, which is what lets the theme drive the modeline
    /// through the `set-syntax-color` it already has.
    ///
    /// `strip` is needed only by the filled segments — see [`Strip`].
    #[allow(clippy::too_many_arguments)]
    fn draw_segments(
        &mut self,
        segments: &[modeline::Segment],
        x: i32,
        y: i32,
        cols: usize,
        default: Color,
        strip: Strip,
        editor: &Editor,
    ) {
        let mut x = x;
        let mut left = cols;
        for seg in segments {
            if left == 0 {
                return;
            }
            let text = truncate(&seg.text, left);
            // Cells, matching what `truncate` measured — a character count here
            // would let a segment of combining marks underflow `left`.
            //
            // `saturating_sub` and an assertion rather than a bare `-`, because
            // this subtraction is only safe if `truncate` never answers wider
            // than its budget, and that is a promise made in another function.
            // It was once broken — `str_cells` and `char_cells` disagreed about
            // a tab — and the symptom was the editor *panicking* in a modeline,
            // which is a bad way to learn about an off-by-one. The invariant is
            // restored and tested at both ends; this keeps a future regression a
            // failing test rather than a crash in someone's session.
            let used = str_cells(&text);
            debug_assert!(used <= left, "truncate({:?}, {left}) gave {used}", seg.text);
            left = left.saturating_sub(used);
            // The face answers for weight and slant here too, and the segment's
            // own `bold` stacks with it rather than being replaced: that flag is
            // the modeline's *structural* emphasis — the buffer name is bold
            // because it is the buffer name — while the theme's is a claim about
            // the face, and both are true at once. There is no tri-state to
            // resolve on this side, since a segment cannot say "upright".
            let (color, style) = match seg.face {
                Some(kind) => (
                    rgb(editor.theme.color(kind, editor.settings.foreground)),
                    editor.theme.style(kind),
                ),
                None => (default, FaceStyle::default()),
            };
            // A filled segment swaps the two: the face becomes a block the
            // height of the whole strip, and the ink becomes the strip. Full
            // height rather than the text row, so the pill meets the bevel at
            // both edges and reads as part of the bar rather than as a label
            // floating in it — which also means it is drawn from the strip's own
            // top, not from `y`, which has already been centred.
            let color = if seg.filled && !text.is_empty() {
                let w = used as i32 * self.cell_w;
                self.fill(x, strip.y, w, strip.h, color);
                strip.ground
            } else {
                color
            };
            // Through `draw_run` rather than `draw_weighted`, because italic is
            // a face out of the on-demand map and only the [`Cut`] path can name
            // one. At `pct` 100 the two advance identically — `scaled(cw, 100)`
            // is `cw` — so the strip is measured exactly as it was.
            x = self.draw_run(
                &text,
                x,
                y,
                color,
                Cut {
                    pct: 100,
                    bold: seg.bold || style.bold,
                    italic: style.italic,
                    family: Family::Mono,
                },
            );
        }
    }

    // --- completion popup -------------------------------------------------

    /// The candidate list for a completing prompt, in whichever of the two
    /// popup styles is configured. A no-op for `Minibuffer`, for `:`/`/` (they
    /// have no candidates) and when no prompt is open — in all three cases the
    /// status strip drawn above is already the whole story.
    ///
    /// One function rather than one per style: the two boxes differ in where
    /// they sit and whether they have a frame, not in how a row is drawn.
    fn draw_completion(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        let Some(p) = editor.prompt.as_ref() else {
            return;
        };
        let style = editor.settings.completion_style;
        // A question with no candidate list — a `read-string`, or the
        // yes-or-no guard in front of a discard — gets the centered box too
        // when that is the style, minus the rows. The complaint it answers is
        // that such a prompt landed on the modeline of whichever pane was
        // focused, one line high, in the corner. `:` and `/` stay on the strip:
        // `/` moves the buffer under it as you type, and a scrim over the match
        // would hide the one thing an incremental search exists to show.
        let listing = p.completes();
        let asking = matches!(
            p.kind,
            zemacs_core::PromptKind::Lisp { .. } | zemacs_core::PromptKind::Confirm
        );
        let framed = style == CompletionStyle::Center;
        if style == CompletionStyle::Minibuffer || !(listing || (framed && asking)) {
            return;
        }

        // One row for "no matches" so the box never collapses to nothing, and
        // none at all for a prompt that has nothing to list.
        let want = if listing { p.matches.len().clamp(1, POPUP_ROWS) } else { 0 };
        let mut b = if framed {
            center_popup(w, h, status_h, self.line_h, self.cell_w, want)
        } else {
            bottom_popup(w, h, status_h, self.line_h, want)
        };
        if !listing {
            // No candidate rule under the input line, so no room for one.
            b.h -= 2 * PADV + 1;
        }

        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let accent = accent(editor);
        let panel_c = rgb(popup_bg(editor, 0.0));
        let rule_c = rgb(mix(bg, fg, 0.20));
        let border_c = rgb(popup_border(editor, 0.50));
        let sel_bg = rgb(mix(bg, accent, 0.22));
        let row_c = rgb(mix(bg, fg, 0.78));
        let label_c = rgb(editor.theme.color(HlKind::Keyword, fg));
        let count_c = rgb(mix(bg, fg, 0.45));
        let none_c = rgb(editor.theme.color(HlKind::Comment, fg));
        // `match` is a *background*, which is what the face has always said it
        // was and what it has been waiting for something to draw. A band behind
        // the characters the query hit is the only way to show it that survives
        // a row already painted in syntax colours or in the selection's accent.
        let hit_c = rgb(editor.theme.color(HlKind::Match, mix(bg, fg, 0.30)));

        // Scrim over everything drawn so far, so the popup reads as floating.
        // Tinting *towards the theme background* rather than towards black is
        // what makes this work on a light theme too.
        self.fill(0, 0, w, h, rgba(bg, DIM_ALPHA));

        let inset = if framed { 1 } else { 0 };
        let x0 = b.x + inset + PAD;
        let cols = ((b.w - 2 * (inset + PAD)).max(0) / self.cell_w) as usize;
        let bottom = b.y + b.h;
        let count = format!("{}/{}", p.matches.len(), p.items.len());

        let mut y = b.y;
        if framed {
            // Rounded, and the four edge fills that used to draw the border are
            // gone with the corners: `panel` paints the border by filling the
            // larger rounded shape underneath, which is the only way to get a
            // one-pixel outline that follows a curve.
            //
            // Only in this branch. The unframed style is a strip growing off the
            // bottom edge of the window, and a strip with rounded corners meeting
            // a straight edge is a strip that looks broken rather than soft.
            self.drop_shadow(b.x, b.y, b.w, b.h);
            self.panel(b.x, b.y, b.w, b.h, panel_c, border_c);

            y += PADV;
            self.draw_str(&truncate(title_of(&p.label), cols), x0, y, rgb(accent));
            if listing {
                self.draw_right(&count, b.x + b.w - inset - PAD, y, count_c);
            }
            y += self.line_h + PADV;
            self.fill(b.x + inset, y, b.w - 2 * inset, 1, rule_c);
            y += 1 + PADV;
        } else {
            self.fill(b.x, b.y, b.w, b.h, panel_c);
            self.fill(b.x, b.y, b.w, 1, rule_c); // top edge of the panel
            y += PADV;
        }

        // Input line: label, what was typed, caret. `reserve` keeps the typed
        // text from running under the count when there is no title row to put
        // the count on.
        let reserve = if framed { 0 } else { count.chars().count() + 2 };
        let label_cols = p.label.chars().count();
        let text_cols = cols.saturating_sub(label_cols).saturating_sub(reserve);
        // ponytail: the typed text is truncated at its *tail*, so on a very
        // narrow window you stop seeing the characters you just typed. Ceiling:
        // a long path in a 40-column window. Upgrade path: scroll the input line
        // to keep the caret visible, like the candidate list already does.
        let end = self.draw_str(&truncate(&p.label, cols), x0, y, label_c);
        let end = self.draw_str(&truncate(&p.text, text_cols), end, y, rgb(fg));
        self.fill(end, y, 2, self.line_h, rgb(fg));
        if !framed {
            self.draw_right(&count, b.x + b.w - PAD, y, count_c);
        }
        y += self.line_h;
        if !listing {
            return;
        }

        if framed {
            y += PADV;
            self.fill(b.x + inset, y, b.w - 2 * inset, 1, rule_c);
            y += 1 + PADV;
        }

        // Candidates. `visible` has already scrolled the window to hold the
        // selection, so row 0 here is whatever it decided row 0 is.
        let rows = p.visible(b.rows);
        if rows.is_empty() {
            if b.rows > 0 && y + self.line_h <= bottom {
                self.draw_str("  (no matches)", x0, y, none_c);
            }
            return;
        }
        let text_cols = cols.saturating_sub(2); // the "▸ " / "  " marker
        for (i, &(item, text, selected)) in rows.iter().enumerate() {
            let ry = y + i as i32 * self.line_h;
            if ry + self.line_h > bottom {
                break;
            }
            let c = if selected {
                self.fill(b.x + inset, ry, b.w - 2 * inset, self.line_h, sel_bg);
                self.draw_str("▸", x0, ry, rgb(accent));
                rgb(accent)
            } else {
                row_c
            };
            let shown = truncate(text, text_cols);
            let runs = candidate_runs(editor, p, item, &shown);
            let rx = x0 + 2 * self.cell_w;
            // Behind the glyphs, so a hit is legible without taking a colour
            // away from whatever the row was already saying. Cells rather than
            // measured advances: this is a monospace grid, and the one thing it
            // gets wrong is a double-width glyph before the hit.
            // ponytail: CJK in a candidate shifts the band by a cell per wide
            // glyph. Upgrade path: ask `draw_str` where it got to, once it can
            // answer that for a prefix.
            let visible = shown.chars().count();
            for (s, e) in p.match_spans(text) {
                let (s, e) = (s.min(visible), e.min(visible));
                if e > s {
                    let w = (e - s) as i32 * self.cell_w;
                    self.fill(rx + s as i32 * self.cell_w, ry, w, self.line_h, hit_c);
                }
            }
            match runs.is_empty() {
                true => {
                    self.draw_str(&shown, rx, ry, c);
                }
                false => self.draw_coloured(&shown, &runs, rx, ry, c, editor),
            }
        }
    }

    /// One candidate row, painted in runs. Anything no run claims keeps `base`,
    /// so a partly-understood row degrades to the plain one rather than to a
    /// half-coloured mess.
    ///
    /// Segments rather than characters because a run is usually the whole of a
    /// token: `draw_str` already advances by cells and handles wide glyphs, and
    /// walking it per character would rasterise the same string a piece at a
    /// time for no gain.
    fn draw_coloured(
        &mut self,
        text: &str,
        runs: &[(usize, usize, HlKind)],
        x: i32,
        y: i32,
        base: Color,
        editor: &Editor,
    ) {
        let fg = editor.settings.foreground;
        let chars: Vec<char> = text.chars().collect();
        let mut x = x;
        let mut at = 0usize;
        let piece = |r: &mut Self, from: usize, to: usize, c: Color, x: &mut i32| {
            if to > from {
                let s: String = chars[from.min(chars.len())..to.min(chars.len())].iter().collect();
                *x = r.draw_str(&s, *x, y, c);
            }
        };
        for &(s, e, kind) in runs {
            let (s, e) = (s.max(at), e.min(chars.len()));
            if e <= s {
                continue;
            }
            piece(self, at, s, base, &mut x); // the gap before this run
            piece(self, s, e, rgb(editor.theme.color(kind, fg)), &mut x);
            at = e;
        }
        piece(self, at, chars.len(), base, &mut x);
    }

    // --- which-key ---------------------------------------------------------

    /// What continues the half-typed key sequence, in a grid above the status
    /// line.
    ///
    /// A sibling of [`Renderer::draw_completion`] and not a reuse of it: the two
    /// share a *shape* — full width, bottom edge on the status strip, one rule
    /// along the top — and nothing else. A completion box has an input line, a
    /// selection and a count; this has none of those, because it is not a
    /// question. It is a hint about a keystroke the keymap is still going to
    /// receive.
    ///
    /// Which is the whole reason it is drawn here rather than assembled in Lisp
    /// out of things Lisp can already draw with. `message` is one line, and a
    /// prompt — the only other multi-row surface — would *swallow* the next key.
    /// Overlays are the other tempting answer and are also wrong: an overlay is
    /// anchored to a range of buffer text and moves when you type in front of
    /// it, and none of this describes the document.
    ///
    /// Yields to an open prompt rather than stacking under it: `M-x` puts a box
    /// in the same place, and two panels arguing over the bottom of the window
    /// is worse than either.
    fn draw_which_key(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        let items = &editor.which_key;
        if items.is_empty() || editor.prompt.is_some() {
            return;
        }
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let panel_c = rgb(popup_bg(editor, 0.0));
        let rule_c = rgb(mix(bg, fg, 0.20));
        let key_c = rgb(editor.theme.color(HlKind::Keyword, fg));
        let label_c = rgb(mix(bg, fg, 0.78));

        // One document line kept visible above the panel, as the completion box
        // does, so it can never eat the whole window.
        let avail = (h - status_h).max(self.line_h);
        let room = ((avail - self.line_h - 2 * PADV) / self.line_h).max(0) as usize;
        if room == 0 {
            return;
        }
        let widest = items.iter().map(|s| str_cells(s)).max().unwrap_or(0);
        let cols = ((w - 2 * PAD).max(0) / self.cell_w.max(1)) as usize;
        let rows = which_key_rows(widest, items.len(), cols, room);
        let col_w = (widest + WHICH_KEY_GUTTER) as i32 * self.cell_w;

        let box_h = 2 * PADV + rows as i32 * self.line_h;
        let (bx, by) = (0, avail - box_h);
        self.fill(bx, by, w, box_h, panel_c);
        self.fill(bx, by, w, 1, rule_c);

        for (i, item) in items.iter().enumerate() {
            // Column-major: reading a which-key is scanning a column for the key
            // you want, so the alphabet has to run *down* rather than across.
            let (col, row) = (i / rows, i % rows);
            let x = bx + PAD + col as i32 * col_w;
            // Once a column starts past the right edge every later one does too,
            // so this is a `break`. ponytail: the entries in it are simply not
            // drawn — Lisp has already capped the list at `*which-key-limit*`
            // and said in the status line how many it left out.
            if x + col_w > w - PAD && col > 0 {
                break;
            }
            let y = by + PADV + row as i32 * self.line_h;
            let (k, label) = item.split_once(' ').unwrap_or((item, ""));
            let end = self.draw_str(k, x, y, key_c);
            let left = ((w - PAD - end).max(0) / self.cell_w.max(1)) as usize;
            self.draw_str(&truncate(label, left), end + self.cell_w, y, label_c);
        }
    }

    // --- corfu: completion at point -----------------------------------------

    /// Candidates for the word being typed, in a box hanging off the caret.
    ///
    /// The third sibling of [`Renderer::draw_completion`] and [`Renderer::
    /// draw_which_key`], and a third body rather than a shared one — which is
    /// worth stating, because "the minibuffer already draws a candidate list"
    /// is the obvious objection and the shared part is six lines. What
    /// `draw_completion` has that this must not: an *input line*, because there
    /// the query is typed into the box and here it is typed into the document;
    /// a `matches/items` count, which answers a question ("how much did I
    /// narrow it") nobody asks mid-word; `candidate_runs`, which colours a row
    /// out of the prompt's own kind; and a full-window scrim, which is the one
    /// that decides it. Dimming the frame is right for a modal picker and wrong
    /// here — the code around point is what you are choosing *against*, and a
    /// popup that greys it out has hidden the reason you opened it.
    ///
    /// What is genuinely shared is [`Popup`], [`truncate`] and `draw_str`, and
    /// all three are shared.
    ///
    /// Yields to an open prompt for [`Renderer::draw_which_key`]'s reason, and
    /// draws nothing without a caret: no caret means no point on screen, and
    /// this box is only ever about where point is.
    fn draw_completion_at_point(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        let (Some(c), Some(caret)) = (editor.completion(), self.caret) else {
            return;
        };
        if c.rows.is_empty() || editor.prompt.is_some() {
            return;
        }
        let parsed: Vec<Row<'_>> = c.rows.iter().map(|s| Row::parse(s)).collect();
        // Every column is sized against the *whole* list rather than against the
        // rows on screen, so scrolling with `C-n` does not shuffle the layout
        // under the selection.
        let name_w = parsed.iter().map(|r| str_cells(r.label)).max().unwrap_or(0);
        let detail_w = parsed.iter().map(|r| str_cells(r.detail)).max().unwrap_or(0);
        let widest = KIND_COLS + name_w + if detail_w > 0 { detail_w + 2 } else { 0 };
        let b = point_popup(caret, w, h, status_h, self.line_h, widest, c.rows.len());
        if b.rows == 0 {
            return;
        }

        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let accent = accent(editor);
        // A shade lighter than the which-key panel: that one sits against the
        // status strip and this one floats over live code, so it has to be told
        // apart from the text under it rather than from the chrome beside it.
        // The border does the rest. An *elevation* off the shared `popup` face
        // rather than its own ratio, so a theme that recolours panels moves this
        // one with the others and keeps the gap between them.
        let panel_c = rgb(popup_bg(editor, 0.04));
        let border_c = rgb(popup_border(editor, 0.45));
        // Deeper than the old 0.22 and no longer the only mark of the selection:
        // the accent bar down the left edge is what your eye actually lands on,
        // and it survives a theme whose function colour is close to the panel.
        let sel_bg = rgb(mix(bg, accent, 0.30));
        let row_c = rgb(mix(bg, fg, 0.78));
        let dim_c = rgb(mix(bg, fg, 0.45));

        self.drop_shadow(b.x, b.y, b.w, b.h);
        self.panel(b.x, b.y, b.w, b.h, panel_c, border_c);

        let x0 = b.x + PAD;
        let cols = ((b.w - 2 * PAD).max(0) / self.cell_w.max(1)) as usize;
        let (first, rows) = c.visible(b.rows);
        for (i, row) in rows.iter().enumerate() {
            let ry = b.y + PADV + i as i32 * self.line_h;
            let row = Row::parse(row);
            let selected = first + i == c.selected;
            if selected {
                // Inset by the border rather than over it: the frame is what
                // separates the box from the code, and a selection that painted
                // across it would put a hole in that on one row.
                self.fill(b.x + 1, ry, b.w - 2, self.line_h, sel_bg);
                self.fill(b.x + 1, ry, SEL_BAR, self.line_h, rgb(accent));
            }
            // The kind badge: a tinted chip with a letter in it, which is the
            // one part of a candidate you read without reading. Colour comes
            // from the *theme's* face for that kind, so `function` in the list
            // is the same hue as a function call in the buffer behind it — and a
            // theme change recolours the popup for free.
            let kind_c = editor.theme.color(row.kind, fg);
            self.fill(
                x0,
                ry + 1,
                KIND_COLS as i32 * self.cell_w - self.cell_w / 2,
                self.line_h - 2,
                rgb(mix(bg, kind_c, 0.28)),
            );
            self.draw_str(row.badge(), x0 + self.cell_w / 4, ry, rgb(kind_c));

            // Name, then detail — and the detail is cut first when the box is
            // narrow, because a truncated identifier is not a candidate you can
            // recognise and a truncated type still is.
            let nx = x0 + KIND_COLS as i32 * self.cell_w;
            let room = cols.saturating_sub(KIND_COLS);
            let name = truncate(row.label, room);
            let end = self.draw_weighted(
                &name,
                nx,
                ry,
                if selected { rgb(fg) } else { row_c },
                selected,
            );
            let left = room.saturating_sub(str_cells(&name) + 2);
            if left > 0 && !row.detail.is_empty() {
                self.draw_str(&truncate(row.detail, left), end + 2 * self.cell_w, ry, dim_c);
            }
        }
        // A thumb, only when the list is longer than the box — otherwise the
        // popup would grow a permanent stripe that means nothing.
        self.scrollbar(&b, first, rows.len(), c.rows.len(), rgb(mix(bg, fg, 0.35)));
        self.draw_completion_doc(editor, c, &b, w, h, status_h);
    }

    /// The documentation for the highlighted candidate, in a second box beside
    /// the first — vscode's shape, and the only surface in this editor that
    /// answers "what *is* this thing" without leaving the word you are typing.
    ///
    /// To the right of the list when there is room and to its left otherwise,
    /// which is the same rule [`point_popup`] uses vertically and for the same
    /// reason: near the end of a long line the right side is where there is no
    /// room at all. Never above or below — the two boxes have to read as one
    /// object, and a stack of three would be taller than the pane.
    ///
    /// Its own height, and *not* the list's: two candidates with a paragraph of
    /// documentation between them is the ordinary case, and clipping the
    /// paragraph to two lines to keep the boxes level would throw away the
    /// thing this panel exists to show. It shares the list's top edge and grows
    /// down from there until it runs out of window.
    ///
    /// Syntax-highlighted through `doc_spans`, which the *app* fills in: see
    /// [`Completion::doc_spans`]. No spans yet draws as plain text, which is
    /// what the first frame after a selection move gets.
    fn draw_completion_doc(
        &mut self,
        editor: &Editor,
        c: &Completion,
        list: &Popup,
        w: i32,
        h: i32,
        status_h: i32,
    ) {
        if c.doc.is_empty() {
            return;
        }
        let fg = editor.settings.foreground;
        let widest = c.doc.iter().map(|s| str_cells(s)).max().unwrap_or(0);
        let cols = widest.clamp(1, DOC_POPUP_COLS);
        let box_w = cols as i32 * self.cell_w + 2 * PAD;
        let right = list.x + list.w + DOC_GAP;
        let x = if right + box_w <= w {
            right
        } else {
            (list.x - DOC_GAP - box_w).max(0)
        };
        // Down to the status strip and no further, so the box never covers the
        // modeline or the minibuffer — `POPUP_ROWS` is the taste and this is
        // the hard limit.
        let room = (((h - status_h) - list.y - 2 * PADV) / self.line_h.max(1)).max(0) as usize;
        let rows = c.doc.len().min(POPUP_ROWS).min(room);
        if rows == 0 {
            return;
        }
        let box_h = 2 * PADV + rows as i32 * self.line_h;

        self.drop_shadow(x, list.y, box_w, box_h);
        // Sunk a touch below the list it hangs off, which is what says "this is
        // about that" rather than "this is a second menu".
        self.panel(
            x,
            list.y,
            box_w,
            box_h,
            rgb(popup_bg(editor, 0.02)),
            rgb(popup_border(editor, 0.30)),
        );

        // `doc_spans` are offsets into the doc joined by newlines, which is the
        // form the parser was handed — so the running total is what turns a
        // span back into a column on a row.
        let mut at = 0usize;
        let mut si = 0usize;
        let spans = c.doc_spans.as_deref().unwrap_or(&[]);
        for (i, line) in c.doc.iter().take(rows).enumerate() {
            let ry = list.y + PADV + i as i32 * self.line_h;
            let n = line.chars().count();
            let (next, runs) = spans_for_line(spans, si, at, at + n);
            si = next;
            let lx = x + PAD;
            for (col, ch) in truncate(line, cols).chars().enumerate() {
                let kind = runs
                    .iter()
                    .find(|&&(s, e, _)| (s..e).contains(&col))
                    .map_or(HlKind::Comment, |&(_, _, k)| k);
                self.draw_char(
                    ch,
                    lx + col as i32 * self.cell_w,
                    ry,
                    rgb(editor.theme.color(kind, fg)),
                );
            }
            at += n + 1; // the newline the parser saw
        }
    }

    // --- the right-click menu -----------------------------------------------

    /// The menu under the pointer, and the box [`Renderer::context_menu_row`]
    /// hit-tests against.
    ///
    /// The two share [`Renderer::context_menu_box`] rather than each doing the
    /// arithmetic, which is the whole reason the hit test lives on the renderer
    /// at all: a menu you can see one row of and click a different one is the
    /// bug this design rules out rather than tests for.
    fn draw_context_menu(&mut self, editor: &Editor, w: i32, h: i32) {
        let Some(menu) = &editor.context_menu else {
            return;
        };
        let b = context_menu_box(menu, w, h, self.cell_w, self.line_h);
        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        let accent = accent(editor);

        self.drop_shadow(b.x, b.y, b.w, b.h);
        self.panel(
            b.x,
            b.y,
            b.w,
            b.h,
            rgb(popup_bg(editor, 0.06)),
            rgb(popup_border(editor, 0.45)),
        );

        for (i, (label, _)) in menu.items.iter().enumerate() {
            let ry = b.y + PADV + i as i32 * self.line_h;
            let hot = menu.hover == Some(i);
            if hot {
                self.fill(b.x + 1, ry, b.w - 2, self.line_h, rgb(mix(bg, accent, 0.30)));
                self.fill(b.x + 1, ry, SEL_BAR, self.line_h, rgb(accent));
            }
            let colour = if hot { rgb(fg) } else { rgb(mix(bg, fg, 0.78)) };
            self.draw_str(label, b.x + PAD, ry, colour);
        }
    }

    /// Which row of the menu is under `(x, y)`, in pixels. `None` for a point
    /// outside the box or in its padding.
    pub fn context_menu_row(&self, editor: &Editor, x: i32, y: i32) -> Option<usize> {
        let menu = editor.context_menu.as_ref()?;
        let area = self.content_area();
        let b = context_menu_box(menu, area.w, area.h, self.cell_w, self.line_h);
        if x < b.x || x >= b.x + b.w || y < b.y + PADV || y >= b.y + b.h - PADV {
            return None;
        }
        let i = ((y - b.y - PADV) / self.line_h.max(1)) as usize;
        (i < menu.items.len()).then_some(i)
    }

    // --- the hover box --------------------------------------------------------

    /// What the pointer is resting on, in a box beside it — a diagnostic's
    /// message when you hover the mark in the gutter.
    ///
    /// The fourth body of this shape, after [`Renderer::draw_completion`],
    /// [`Renderer::draw_which_key`] and [`Renderer::draw_completion_at_point`],
    /// and by far the smallest, because it is the only one with **nothing to
    /// select**: no rows, no highlight, no scrollbar, no input line. That is not
    /// a coincidence — a hover box you can navigate is a box that has taken the
    /// keyboard, and the keyboard already has [`Renderer::draw_completion`] for
    /// that. What it shares is [`Popup`], [`wrap_text`] and `draw_str`.
    ///
    /// No border accent and a flatter panel than the completion popup: this
    /// appears without being asked for, and a box that arrives under your hand
    /// uninvited should read as an annotation rather than as a dialog.
    fn draw_tooltip(&mut self, editor: &Editor, frame_index: usize, w: i32, h: i32) {
        let Some(tip) = editor.tooltip.as_ref().filter(|t| t.frame == frame_index) else {
            return;
        };
        let cols = (((w - 2 * PAD) / self.cell_w.max(1)).max(1) as usize).min(TOOLTIP_COLS);
        let rows = wrap_text(tip.text.trim(), cols);
        if rows.is_empty() {
            return;
        }
        let b = tooltip_box(&rows, (tip.x, tip.y), w, h, self.cell_w, self.line_h);
        if b.rows == 0 {
            return;
        }

        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        self.drop_shadow(b.x, b.y, b.w, b.h);
        // No accent in this border, unlike every other panel — see above. Not
        // `popup-border`, either, for the same reason: the face is the colour a
        // theme picked to say "this box is the thing you are looking at", and
        // this box is not.
        self.panel(
            b.x,
            b.y,
            b.w,
            b.h,
            rgb(popup_bg(editor, 0.06)),
            rgb(mix(bg, fg, 0.30)),
        );
        for (i, row) in rows.iter().take(b.rows).enumerate() {
            let ry = b.y + PADV + i as i32 * self.line_h;
            self.draw_str(row, b.x + PAD, ry, rgb(mix(bg, fg, 0.88)));
        }
    }

    // --- the image's notice ---------------------------------------------------

    /// The [`Notice`](zemacs_core::Notice): prose from the image in a box at the
    /// bottom-right of the frame, above the modeline.
    ///
    /// The tooltip's body with two differences. It shows the **tail** when the
    /// text is taller than the box, because the caller is a stream and the
    /// newest words are the ones being waited for — a thumb says there is more
    /// above. And it has the completion popup's border rather than the tooltip's
    /// plain one, because this box was put up on purpose to be read.
    ///
    /// Re-wrapped every frame rather than cached: a reply is a few kilobytes and
    /// a frame is drawn only when something changed, so a cache would be a
    /// second copy of the text to keep in step for no measurable saving.
    ///
    /// ponytail: [`wrap_text`] collapses runs of spaces, so a code block in an
    /// answer loses its indentation. Upgrade path: wrap a line that starts with
    /// whitespace by cutting at `cols` instead of at words.
    fn draw_notice(&mut self, editor: &Editor, w: i32, h: i32, status_h: i32) {
        let Some(n) = editor.notice.as_ref() else {
            return;
        };
        let cols = (((w - 2 * NOTICE_MARGIN - 2 * PAD) / self.cell_w.max(1)).max(1) as usize)
            .min(NOTICE_COLS);
        let rows = wrap_text(n.text.trim_end(), cols);
        let title = truncate(n.title.trim(), cols);
        let head = usize::from(!title.is_empty());
        let widest = rows.iter().map(|r| str_cells(r)).chain([str_cells(&title)]).max();
        let want = head + rows.len();
        let (cw, lh) = (self.cell_w, self.line_h);
        let b = notice_box(widest.unwrap_or(0), want, w, h, status_h, cw, lh);
        if b.rows <= head {
            return;
        }

        let (bg, fg) = (editor.settings.background, editor.settings.foreground);
        self.drop_shadow(b.x, b.y, b.w, b.h);
        let (fill, border) = (popup_bg(editor, 0.04), popup_border(editor, 0.45));
        self.panel(b.x, b.y, b.w, b.h, rgb(fill), rgb(border));
        let x = b.x + PAD;
        if head == 1 {
            self.draw_weighted(&title, x, b.y + PADV, rgb(accent(editor)), true);
        }
        let shown = b.rows - head;
        let first = rows.len() - shown;
        for (i, row) in rows[first..].iter().enumerate() {
            let ry = b.y + PADV + (head + i) as i32 * self.line_h;
            self.draw_str(row, x, ry, rgb(mix(bg, fg, 0.88)));
        }
        self.scrollbar(&b, first, shown, rows.len(), rgb(mix(bg, fg, 0.35)));
    }

    /// A translucent smear under a floating box, so it reads as being *over* the
    /// code rather than cut into it.
    ///
    /// Three rings rather than a blur: the canvas is in [`BlendMode::Blend`], so
    /// stacking three cheap rectangles at a low alpha gives a falloff for the
    /// price of three fills, and a real blur would mean a texture.
    ///
    /// Rounded to the same radius as the panel that will land on top. Square
    /// ones were fine when the panels were square; under a rounded panel the
    /// four corners of the shadow stick out past the curve as three little
    /// grey steps, which is more visible than the shadow itself.
    fn drop_shadow(&mut self, x: i32, y: i32, w: i32, h: i32) {
        for (i, a) in [(1, 40u8), (2, 26), (3, 14)] {
            self.fill_rounded(x + i, y + i, w, h, PANEL_RADIUS, Color::RGBA(0, 0, 0, a));
        }
    }

    /// The thumb down the inside of a popup's right edge. Nothing at all when
    /// every row is on screen.
    fn scrollbar(&mut self, b: &Popup, first: usize, shown: usize, total: usize, color: Color) {
        if shown == 0 || total <= shown {
            return;
        }
        let track = b.h - 2 * PADV;
        let thumb = (track * shown as i32 / total as i32).max(self.line_h / 2);
        let top = b.y + PADV + (track - thumb) * first as i32 / (total - shown) as i32;
        self.fill(b.x + b.w - 1 - SCROLLBAR_W, top, SCROLLBAR_W, thumb, color);
    }

    // --- primitives -------------------------------------------------------

    /// Fold one draw call's parameters into this frame's digest. FNV-1a: an xor
    /// and a multiply per word, four words per call. A full screen is three or
    /// four thousand calls, so the whole frame's digest costs tens of
    /// microseconds against a 16 ms budget — and buys back a 16 ms present.
    ///
    /// It does not have to be collision-proof, only cheap and total: every
    /// parameter that reaches the canvas goes in, so two frames with the same
    /// digest drew the same picture short of a 64-bit accident.
    #[inline]
    fn mark(&mut self, words: [u64; 4]) {
        let mut h = self.drawn;
        for w in words {
            h = (h ^ w).wrapping_mul(FNV_PRIME);
        }
        self.drawn = h;
    }

    /// Confine every following draw to `a`. Nothing else in the renderer knows
    /// about pane boundaries — this is what keeps a long line, a wide selection
    /// or an overhanging glyph inside the window it belongs to.
    fn set_clip(&mut self, a: Area) {
        let r = Rect::new(a.x, a.y, a.w.max(0) as u32, a.h.max(0) as u32);
        self.canvas.set_clip_rect(Some(r));
        // In the digest even though it draws nothing: it decides what the calls
        // after it are *allowed* to draw, so two frames whose panes moved can
        // otherwise issue the identical list of blits.
        self.mark([TAG_CLIP, pack(a.x, a.y), pack(a.w, a.h), 0]);
    }

    fn clear_clip(&mut self) {
        self.canvas.set_clip_rect(None);
        self.mark([TAG_CLIP, 0, 0, 1]);
    }

    /// Draw a terminal's cell grid.
    ///
    /// Deliberately not the text path. A terminal carries a colour per cell and
    /// its own cursor, and both are gone by the time the grid has been
    /// flattened into the buffer's rope — the rope is what the buffer switcher
    /// and `buffer-string` read, this is what the eye reads.
    ///
    /// Rows past the bottom of the pane are dropped rather than scrolled: the
    /// grid is sized to the pane by `Term::sync`, so an overflowing row means a
    /// resize is one frame behind, not that there is anything more to show.
    fn draw_terminal(&mut self, screen: &Screen, doc: Area, bg: Color, cursor: Color) {
        for row in 0..screen.rows {
            let y = doc.y + row as i32 * self.line_h;
            if y + self.line_h > doc.y + doc.h {
                break;
            }
            for col in 0..screen.cols {
                let x = doc.x + col as i32 * self.cell_w;
                if x + self.cell_w > doc.x + doc.w {
                    break;
                }
                let Some(cell) = screen.cell(row, col) else {
                    continue;
                };
                let cell_bg = Color::RGB(cell.bg[0], cell.bg[1], cell.bg[2]);
                // Only when it differs from the pane's own background: an 80×24
                // grid is 1920 fills a frame, nearly all of them the same colour
                // the pane was already cleared to.
                if cell_bg != bg {
                    self.fill(x, y, self.cell_w, self.line_h, cell_bg);
                }
                let cell_fg = Color::RGB(cell.fg[0], cell.fg[1], cell.fg[2]);
                self.draw_char(cell.c, x, y, cell_fg);
                // The *foreground*. It was `cell_bg`, which drew every underline
                // in the colour of the thing behind it — and since almost every
                // cell keeps the pane's own background, that is an underline
                // painted in the background over the background. Invisible, on
                // exactly the cells where an underline is most often asked for.
                if cell.underline {
                    self.fill(x, y + self.line_h - 1, self.cell_w, 1, cell_fg);
                }
            }
        }

        // The block cursor last, so it sits over the character it is on and
        // that character is redrawn in the background colour to stay legible.
        if let Some((row, col)) = screen.cursor {
            let (x, y) = (
                doc.x + col as i32 * self.cell_w,
                doc.y + row as i32 * self.line_h,
            );
            if x + self.cell_w <= doc.x + doc.w && y + self.line_h <= doc.y + doc.h {
                self.fill(x, y, self.cell_w, self.line_h, cursor);
                if let Some(cell) = screen.cell(row, col) {
                    self.draw_char(cell.c, x, y, bg);
                }
            }
        }
    }

    /// Take the keyboard. macOS does not reliably send `FocusGained` for a
    /// window the application opened itself, so a new frame has to ask.
    pub fn focus(&mut self) {
        self.canvas.window_mut().raise();
    }

    /// Advance and line height in pixels — what the app divides a pane by to
    /// tell the shell how many columns and rows it has.
    pub fn cell_size(&self) -> (i32, i32) {
        (self.cell_w, self.line_h)
    }

    /// A cursor rect, trimmed to `pane`. The cursor legitimately sits one cell
    /// *past* the last column — end of line in insert mode, see [`cursor_pos`] —
    /// and a whole cell there overhangs the neighbouring pane. The clip rect
    /// would hide it; trimming means we never ask SDL to draw it at all.
    ///
    /// `h` rather than [`Renderer::line_h`] because a line an overlay has scaled
    /// owns several rows, and a cursor one row tall on a heading looks like a
    /// cursor on the line above it.
    fn draw_cursor(&mut self, x: i32, y: i32, w: i32, h: i32, pane: Area, color: Color) {
        self.fill(x, y, w.min(pane.x + pane.w - x), h, color);
    }

    /// Blit an overlay image into the row whose top-left is `(x, y)`.
    ///
    /// Uploaded once and kept — the id is a hash of the job that produced the
    /// pixels, so previewing the same equation again is a cache hit rather than
    /// a second texture. Straight (unpremultiplied) alpha, which is what
    /// [`BlendMode::Blend`] expects and what `zemacs-latex` promises.
    ///
    /// Vertical placement is the whole point of `Image::depth`, and there is now
    /// one rule for every size: **the image's baseline lands on the baseline of
    /// the last row it needs**. `$x_1$` is shorter than the ascent, needs one
    /// row, and so hangs its `depth` pixels below the text baseline exactly as
    /// the surrounding descenders do. A display equation needs several, and
    /// claims them *upward* from that baseline — which is safe only because
    /// [`Renderer::draw_document`] has grown the line it starts on to hold them,
    /// so upward means into rows the fragment owns rather than over the text
    /// above. Before rows could vary in height this had to hang from the top of
    /// its single row and hope the fragment's own blank source lines caught it.
    ///
    /// ponytail: no *horizontal* reflow. Nothing to the right of an image moves,
    /// so an image wider than the cells its substitution reserved paints over
    /// the text after it — which is only ever a rounding cell, since the
    /// reservation is `ceil(width / cell_w)`. The clip rect keeps it inside the
    /// pane. Upgrade path is a per-line table of cell advances.
    fn draw_image(&mut self, editor: &Editor, id: ImageId, x: i32, y: i32) {
        let Some(image) = editor.image(id) else {
            return;
        };
        let (w, h, depth) = (image.width, image.height, image.depth as i32);
        let rows = image_rows(h, image.depth, self.line_h, self.ascent) as i32;
        let iy = y + (rows - 1) * self.line_h + self.ascent + depth - h as i32;
        self.blit_image(id, image, x, iy, w, h);
    }

    /// Upload if this is the first sighting, then blit into `(x, y, w, h)`.
    ///
    /// The whole of the texture cache's use, shared by the cell grid above and
    /// by [`Renderer::draw_scene`] below. Where the box comes from is the
    /// caller's business — a grid works it out from `line_h` and `ascent`, a
    /// scene was handed it by the layout engine — but the cache, the failure
    /// contract and the digest fold are one thing and belong in one place.
    fn blit_image(&mut self, id: ImageId, image: &Image, x: i32, y: i32, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return; // SDL rejects an empty destination and there is nothing to see
        }
        // Split borrows: the cache needs `&mut images` while uploading needs the
        // creator, and blitting needs `&mut canvas`.
        let Renderer {
            images,
            textures,
            canvas,
            ..
        } = self;
        let slot = images
            .entry(id)
            .or_insert_with(|| image_texture(textures, image));
        let Some(tex) = slot else { return };
        let _ = canvas.copy(tex, None, Rect::new(x, y, w, h));
        self.mark([id, pack(x, y), pack(w as i32, h as i32), 0]);
        self.draws += 1;
    }

    /// [`Renderer::fill`] with its corners taken off.
    ///
    /// Three rectangles and four blits. The rectangles are the box minus its
    /// corner squares — a full-width band through the middle, and a narrowed
    /// band at the top and at the bottom — and the four blits are the quadrants
    /// of one cached alpha mask, tinted to `color` on the way down. The mask is
    /// the only antialiased thing in this renderer that is not a glyph, and it
    /// is antialiased for the same reason: a stair-stepped curve at this size is
    /// not a rounded corner, it is a chipped one.
    ///
    /// Falls back to a square [`Renderer::fill`] when the radius is zero, when
    /// the box is too small to hold one, or when the mask will not upload. A
    /// panel that draws square is a panel that draws.
    fn fill_rounded(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        // Never more than half the shorter side, or the two corners on that side
        // would overlap and the bands between them would have negative width.
        let r = radius.min(w / 2).min(h / 2);
        if r <= 0 {
            return self.fill(x, y, w, h, color);
        }

        // Split borrows, as `blit_image` does: the cache needs `&mut corners`
        // and the blit needs `&mut canvas`.
        let Renderer {
            corners,
            textures,
            canvas,
            ..
        } = self;
        let Some(tex) = corners.entry(r).or_insert_with(|| corner_texture(textures, r)) else {
            return self.fill(x, y, w, h, color);
        };
        tex.set_color_mod(color.r, color.g, color.b);
        tex.set_alpha_mod(color.a);
        let rw = r as u32;
        for (sx, sy, dx, dy) in [
            (0, 0, x, y),                            // top-left
            (r, 0, x + w - r, y),                    // top-right
            (0, r, x, y + h - r),                    // bottom-left
            (r, r, x + w - r, y + h - r),            // bottom-right
        ] {
            let _ = canvas.copy(tex, Rect::new(sx, sy, rw, rw), Rect::new(dx, dy, rw, rw));
        }
        self.draws += 4;
        // The colour goes in the digest by hand. `fill` folds its own in, but
        // these four blits do not go through `fill` — and a parameter that
        // reaches the canvas without reaching `mark` does not produce a wrong
        // pixel, it produces a frame that is never presented. See `mark`.
        self.mark([
            pack(x, y),
            pack(w, h),
            r as u64,
            u32::from_be_bytes([color.r, color.g, color.b, color.a]) as u64,
        ]);

        // The three bands, after the corners so their own `mark` calls fold in
        // too — and it does not matter which order the pixels land in, since
        // none of these four regions overlaps another.
        self.fill(x, y + r, w, h - 2 * r, color);
        self.fill(x + r, y, w - 2 * r, r, color);
        self.fill(x + r, y + h - r, w - 2 * r, r, color);
    }

    /// A floating box: a rounded panel with a one-pixel rounded border.
    ///
    /// Two fills rather than a fill and a [`Renderer::stroke`], because a stroke
    /// is four straight rectangles and would leave four square tabs sticking out
    /// past a rounded fill's corners. Painting the border colour at the full
    /// size and the panel colour one pixel inside it gives a border that follows
    /// the curve, antialiased, for the price of one extra rounded fill — and it
    /// is the same trick as knocking a glyph out of a pill: the outline is what
    /// is left of the larger shape.
    fn panel(&mut self, x: i32, y: i32, w: i32, h: i32, fill: Color, border: Color) {
        self.fill_rounded(x, y, w, h, PANEL_RADIUS, border);
        self.fill_rounded(x + 1, y + 1, w - 2, h - 2, PANEL_RADIUS - 1, fill);
    }

    fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.canvas.set_draw_color(color);
        let _ = self.canvas.fill_rect(Rect::new(x, y, w as u32, h as u32));
        self.mark([TAG_FILL, pack(x, y), pack(w, h), bits(color)]);
        self.draws += 1;
    }

    /// Returns the x just past the last cell, so callers can chain / place a bar.
    fn draw_str(&mut self, s: &str, x: i32, y: i32, color: Color) -> i32 {
        self.draw_weighted(s, x, y, color, false)
    }

    /// `draw_str`, optionally in the bold face. Returns the x just past the
    /// last cell. Bold is *metrically* the same — the cell width never changes,
    /// so a bold run cannot shift the columns after it.
    ///
    /// A wide character advances two cells and a combining mark none, exactly as
    /// in the document: a buffer named `日本語.txt` has to measure the same on the
    /// modeline as it does in the switcher, or one of them wraps early.
    ///
    /// The body cut of [`Renderer::draw_run`] and nothing else. `scaled(cw, 100)`
    /// is `cw`, so the chrome steps by exactly the cells it always did; what it
    /// buys is that chrome and document text reach the glyph cache by one road.
    fn draw_weighted(&mut self, s: &str, x: i32, y: i32, color: Color, bold: bool) -> i32 {
        self.draw_run(s, x, y, color, Cut { bold, ..Cut::plain(100) })
    }

    /// `draw_str`, but `x` is where the text should *end*. Same glyph path.
    fn draw_right(&mut self, s: &str, x: i32, y: i32, color: Color) {
        let w = str_cells(s) as i32 * self.cell_w;
        self.draw_str(s, x - w, y, color);
    }

    /// One character of chrome in the body face — a terminal cell, a line of a
    /// docstring. [`Renderer::draw_str`] for the callers that already own the
    /// column.
    fn draw_char(&mut self, c: char, x: i32, y: i32, color: Color) {
        self.draw_glyph(c, x, y, color, Cut::plain(100));
    }

    // --- typeset text -----------------------------------------------------

    /// One glyph in whatever face `cut` names.
    ///
    /// The cut names a face; [`Renderer::glyph_face`] says whether *this
    /// character* is really set in it, and is the same call the measure makes.
    ///
    /// Resolving a face costs an integer multiply and a clamp per glyph, and
    /// every character of every frame comes through here now that the chrome does
    /// too. That is a few thousand cycles across a whole screenful, against a
    /// `copy` per glyph on the line below it — which is the trade that makes one
    /// road to the cache affordable rather than merely tidy.
    ///
    /// U+2500..U+259F — box drawing and block elements — are the one range set
    /// differently on a row taller than the font: blitted from the row's top
    /// and stretched over the whole extra, so `│` meets the `│` below it the
    /// way a terminal with a line-height setting draws it. Here and not in
    /// [`Renderer::draw_glyph_in`], so a scene, which places its own glyphs and
    /// has no rows, never sees it.
    fn draw_glyph(&mut self, c: char, x: i32, y: i32, color: Color, cut: Cut) {
        let key = self.glyph_face(self.cut_key(cut), c);
        if self.grow > 0 && ('\u{2500}'..='\u{259F}').contains(&c) {
            self.draw_glyph_in(c, x, y, color, key, scaled(self.grow, cut.pct));
        } else {
            let y = if self.lead > 0 { y + scaled(self.lead, cut.pct) } else { y };
            self.draw_glyph_in(c, x, y, color, key, 0);
        }
    }

    /// [`Renderer::draw_glyph`] with the face already resolved, and the one
    /// place a glyph reaches the canvas.
    ///
    /// Two callers need the split form. `draw_text_frame` places the blit against
    /// the resolved face's *own* ascent, so it asks first and passes the answer
    /// down rather than asking twice; everything else comes through `draw_glyph`.
    ///
    /// **Which face holds the cut is decided by [`Renderer::body_face`], the same
    /// function [`Renderer::face_font`] asks when it is deciding which handle
    /// *measures* the character.** That is not tidiness: the test was once
    /// written out twice, against `(pct, bold, italic)`, and a family added
    /// underneath one copy and not the other set prose in the monospace face
    /// while spacing it in the proportional one — every glyph a Menlo glyph,
    /// stepped by a Charter advance, with a hole after every `m` and no gap at
    /// all between some words. Two copies of "which face is this" is exactly one
    /// copy too many, and there is now one blit as well as one answer.
    ///
    /// The body cuts are fields and everything else is opened on demand, which is
    /// the whole of the three-way shape this used to be spelled out as. The map's
    /// two bounds are enforced here and in [`cached_face`]; see [`Renderer::faces`].
    ///
    /// `grow` is pixels added to the blit's height — nonzero only for
    /// [`Renderer::draw_glyph`]'s box-drawing case.
    fn draw_glyph_in(&mut self, c: char, x: i32, y: i32, color: Color, key: FaceKey, grow: i32) {
        if c == ' ' || c == '\t' {
            return;
        }
        // Asked before the destructure below, because it reads the renderer whole
        // and that borrow has to be finished before the fields are split out.
        let body = self.body_face(key);
        // Split borrows: the cache needs `&mut` on a face while rasterising needs
        // `&` on its font, and blitting needs `&mut canvas`.
        let Renderer {
            body: plain,
            bold,
            faces,
            symbols,
            symbol_paths,
            font_path,
            prose_path,
            textures,
            canvas,
            ..
        } = self;
        let face = match body {
            Some(false) => plain,
            Some(true) => bold,
            None => {
                let path = face_file(key, font_path, prose_path.as_deref());
                let Some(face) = cached_face(faces, path, key) else {
                    return;
                };
                // Emptied rather than evicted one by one: there is no access
                // order to evict by without keeping one, and a face that has
                // drawn this many distinct characters is a document whose
                // repertoire is the whole cache anyway. Costs a re-rasterisation
                // of what is on screen, once.
                if face.glyphs.len() >= MAX_FACE_GLYPHS && !face.glyphs.contains_key(&c) {
                    face.glyphs.clear();
                }
                face
            }
        };
        // The face the key names may simply not have this character, and asking
        // is the whole of the terminal-icon fix: SDL_ttf answers a missing glyph
        // with a tofu box rather than with a refusal, so a face that is never
        // asked draws one and nobody downstream can tell. See [`symbol_face`],
        // and [`SYMBOL_CANDIDATES`] for what Claude Code's `⏺` and `⎿` were
        // landing on before there was a chain to fall through to.
        //
        // The ASCII gate is [`substituted`]'s, kept for [`substituted`]'s
        // reason: this runs for every visible character of every frame, and
        // `find_glyph` is a C call into FreeType's character map. It is sound
        // here on a narrower argument than the one written there — the monospace
        // face is what *every cell of every buffer* is drawn in, so a font
        // without printable ASCII is not a font this editor can be set in at
        // all, and the gate hides nothing that was ever going to be legible.
        let mine = c.is_ascii() || face.font.find_glyph(c).is_some();
        let tex = if mine {
            face.glyph(textures, c)
        } else {
            symbol_face(symbols, symbol_paths, key.point_size, c)
                .and_then(|face| face.glyph(textures, c))
        };
        // Nothing anywhere has it, or the upload failed. A blank cell, which is
        // what the whole of this used to be.
        let Some((tex, w, h)) = tex else {
            return;
        };
        tex.set_color_mod(color.r, color.g, color.b);
        let _ = canvas.copy(&*tex, None, Rect::new(x, y, *w, *h + grow.max(0) as u32));
        // The key and not only the character, and that is what lets one word
        // shape serve all three faces: a glyph's pixels are a function of the
        // face it came out of, and only the *body* size is implied by the frame
        // seed. Two frames differing only in a heading's scale, or in which
        // family a substituted symbol landed in, would otherwise hash the same
        // and the second would never be presented.
        self.mark([
            TAG_GLYPH ^ u64::from(c),
            pack(x, y),
            pack(i32::from(key.point_size), i32::from(key.style)),
            bits(color),
        ]);
        self.draws += 1;
    }

    /// [`Renderer::draw_weighted`] for a typeset run: draws `s` at `pct` of body
    /// size and answers the x just past it.
    ///
    /// Advances by the *arithmetic* cell width rather than by the face's own,
    /// for the same reason bold does not measure itself: layout is a grid, and a
    /// run that measured itself would put the column its neighbour starts in out
    /// of the renderer's hands. A face opened at 150% of the point size has an
    /// advance within a pixel of 150% of the cell, so the visible effect is
    /// slightly loose or tight tracking on a scaled line — never a wrong column.
    fn draw_run(&mut self, s: &str, x: i32, y: i32, color: Color, cut: Cut) -> i32 {
        let cw = scaled(self.cell_w, cut.pct);
        let mut x = x;
        for c in s.chars() {
            self.draw_glyph(c, x, y, color, cut);
            x += char_cells(c) as i32 * cw;
        }
        x
    }
}

/// A *cut* of the typeface: one family, one size, one weight, one slant — the
/// four things that together decide which font handle rasterises a glyph.
///
/// One value rather than four arguments because it is one decision. The draw
/// loop resolves it per cell (the size from the line, the weight and slant from
/// the overlays covering that cell) and hands it straight down; nothing in
/// between has any business taking the four apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cut {
    /// Percent of the body size, already snapped to a [`SCALE_STEPS`] entry.
    pct: u16,
    bold: bool,
    italic: bool,
    /// Which typeface. **Always [`Family::Mono`] on the cell grid** — a
    /// proportional face would put the cursor and the glyph under it in two
    /// different columns — so only a scene ever names the other one.
    family: Family,
}

impl Cut {
    /// The body face at `pct` — what chrome and a prefix are drawn in.
    fn plain(pct: u16) -> Self {
        Self {
            pct,
            bold: false,
            italic: false,
            family: Family::Mono,
        }
    }
}

/// One font opened at one size and style, with the glyphs it has rasterised.
///
/// Bundled rather than two parallel maps because they die together: a texture
/// cached from one `Font` is meaningless against another, so anything that drops
/// the font must drop the glyphs in the same move.
struct Face {
    font: Font<'static>,
    /// Each texture with its width and height. The size is needed on every
    /// blit, and asking SDL for it is four property lookups — each validating
    /// the handle in a hash table — per glyph per frame, which sampled at
    /// close to a millisecond of a keystroke's draw on a full screen of text.
    /// A glyph's size is fixed the moment it is rasterised, so it is kept then.
    glyphs: HashMap<char, Option<(Texture<'static>, u32, u32)>>,
}

impl Face {
    /// The texture for `c`, rasterised on first sighting. `None` is a character
    /// this face has no glyph for — cached as a failure by [`glyph_texture`], so
    /// a missing symbol is not sent through FreeType sixty times a second.
    ///
    /// `&mut` on the way out because a blit recolours the texture it is about to
    /// copy, which is the whole of why one white glyph serves every colour on
    /// screen.
    fn glyph(
        &mut self,
        textures: &'static TextureCreator<WindowContext>,
        c: char,
    ) -> Option<&mut (Texture<'static>, u32, u32)> {
        self.glyphs
            .entry(c)
            .or_insert_with(|| glyph_texture(textures, &self.font, c))
            .as_mut()
    }
}

/// What identifies a [`Face`]: an absolute point size — already through the
/// display's scale factor and the overlay's percentage — and the three style
/// bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct FaceKey {
    point_size: u16,
    /// Bit 0 bold, bit 1 italic, bit 2 the proportional family.
    ///
    /// The family is a *bit in this byte* rather than a [`Family`] field beside
    /// it, and the reason is the frame digest. [`Renderer::draw_glyph_in`] folds
    /// the key into the digest as its two numbers, so anything that identifies a
    /// face and is not in one of them is a change the digest cannot see — and the
    /// symptom of that is not a wrong pixel but a frame that is never presented,
    /// because two pictures differing only in their typeface hashed the same.
    /// One byte carrying every bit of the decision is the shape that cannot go
    /// out of step with itself.
    style: u8,
}

impl FaceKey {
    /// The body cut: the monospace family at the size the grid itself is set in,
    /// plain or bold. The two [`Renderer`] holds as fields rather than in
    /// [`Renderer::faces`] — see [`Renderer::body_face`], which is the reader of
    /// exactly these two keys.
    fn body(point_size: u16, bold: bool) -> Self {
        Self { point_size, style: u8::from(bold) }
    }

    /// Whether this face is the proportional one — bit 2 of [`FaceKey::style`],
    /// read here rather than spelled out at each of the three call sites that
    /// want it.
    fn prose(self) -> bool {
        self.style & 4 != 0
    }

    /// The same cut in the monospace family — same point size, same weight, same
    /// slant, one family over.
    ///
    /// Clearing bit 2 rather than rebuilding a key, so the answer is always a key
    /// the closed space already contains: every caller of this is *substituting*
    /// one face for another, and a substitution that minted a key would grow the
    /// cache past the [`MAX_FACES`] the whole design is bounded by.
    fn mono(self) -> Self {
        Self { style: self.style & !4, ..self }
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
fn face_key(body_point_size: u16, cut: Cut) -> FaceKey {
    FaceKey {
        point_size: scaled(i32::from(body_point_size), cut.pct).clamp(4, 400) as u16,
        style: u8::from(cut.bold)
            | (u8::from(cut.italic) << 1)
            | (u8::from(cut.family == Family::Prose) << 2),
    }
}

/// The face `key` names, opening it on first sighting. `None` is a face that
/// would not open — see [`open_face`], which caches that failure.
///
/// Both halves of the bound documented on [`Renderer::faces`] are enforced here
/// and nowhere else, so a second caller (a scene's face pre-pass) cannot grow
/// the cache past what a glyph draw would have.
fn cached_face<'a>(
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
fn on_this_box(key: FaceKey, prose: Option<&std::path::Path>) -> FaceKey {
    if key.prose() && prose.is_none() {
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
/// bullets `● ○ ■ ▸ ‣` and most of the arrow and set notation a mathematics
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
fn substituted<'a>(
    key: FaceKey,
    named: impl FnOnce(FaceKey) -> Option<&'a Font<'static>>,
    c: char,
) -> FaceKey {
    if c.is_ascii() || !key.prose() {
        return key;
    }
    match named(key) {
        Some(f) if f.find_glyph(c).is_none() => key.mono(),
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
fn face_file<'a>(
    key: FaceKey,
    mono: &'a std::path::Path,
    prose: Option<&'a std::path::Path>,
) -> &'a std::path::Path {
    match (key.prose(), prose) {
        (true, Some(p)) => p,
        _ => mono,
    }
}

/// Open faces [`Renderer::faces`] will hold. `SCALE_STEPS.len() * 8`, which is
/// the whole key space, so reaching it means the steps grew and this did not.
///
/// Eight and not four since prose arrived: four steps × two weights × two
/// slants × **two families**. That is the entire cost of a second typeface and
/// it is a doubling of a closed number rather than a door opened — the family
/// is [`Family`], which has two variants and no way to acquire a third from a
/// config, so nothing a document can say moves this. A family named by *string*
/// would have made the same product unbounded, which is the whole argument for
/// the enum.
const MAX_FACES: usize = SCALE_STEPS.len() * 8;

/// Glyph textures one [`Face`] will cache. At two hundred and fifty-six
/// characters and a few kilobytes each this is a few megabytes across every
/// face that could exist, and a config using `scale` for headings opens two or
/// three of them holding a few dozen glyphs apiece.
const MAX_FACE_GLYPHS: usize = 256;

/// A font at one size and style, with an empty glyph cache in front of it.
///
/// Fallible rather than optional, and that is what lets the *body* face come out
/// of here too: [`Renderer::new`] and [`Renderer::sync`] have to report a coding
/// font that will not open — there is nothing to fall back to and every cell of
/// every buffer is set in one — while [`cached_face`] throws the reason away and
/// caches the `None`, so a missing file is not re-`stat`ed sixty times a second.
/// One opener for all of them; the two callers differ only in what they do with a
/// refusal.
fn open_face(path: &std::path::Path, key: FaceKey) -> anyhow::Result<Face> {
    let mut font = ttf()?.load_font(path, f32::from(key.point_size)).map_err(|e| {
        anyhow::anyhow!("cannot open font {} at {}pt: {e}", path.display(), key.point_size)
    })?;
    // macOS does not hint at all — CoreText positions glyphs on the real outline
    // and lets the resolution carry it. FreeType's default is full hinting, which
    // snaps stems to the pixel grid and is why the same font looks subtly wrong
    // here next to a native application. Light hints vertically only, which keeps
    // the baseline crisp without distorting letterforms sideways.
    font.set_hinting(Hinting::LIGHT);
    // Synthetic, both of them: FreeType smears the outline for bold and shears
    // it for italic rather than loading designed faces, which is what keeps the
    // advance the grid's and not the font's. A designed italic would need a
    // second file, a second search path, and a per-family table — and would
    // still be drawn on the same monospace grid. It is also exactly what the
    // *body* bold wants: the advance is unchanged, so a bold run occupies the
    // columns a plain one would and the modeline's segments do not shift when a
    // mode name changes.
    let mut style = sdl3::ttf::FontStyle::NORMAL;
    if key.style & 1 != 0 {
        style |= sdl3::ttf::FontStyle::BOLD;
    }
    if key.style & 2 != 0 {
        style |= sdl3::ttf::FontStyle::ITALIC;
    }
    font.set_style(style);
    Ok(Face {
        font,
        glyphs: HashMap::new(),
    })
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
    for dir in FONT_DIRS {
        let dir = match dir.strip_prefix("~/") {
            Some(rest) => match &home {
                Some(h) => h.join(rest),
                None => continue,
            },
            None => PathBuf::from(dir),
        };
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
            let Ok(ctx) = ttf() else { continue };
            let Ok(font) = ctx.load_font(&path, 12.0) else {
                continue; // a file in a font directory that is not a font
            };
            if !font.face_is_fixed_width() {
                continue;
            }
            if let Some(family) = font.face_family_name() {
                // A family arrives once per *file*, and a family shipped as
                // separate weights is several files: "Courier New" is
                // `Courier New.ttf` and `Courier New Bold.ttf`, both answering
                // the same family name. Keeping whichever sorted first set the
                // editor in Courier New Bold. The style name is the tiebreak,
                // and the regular is the one anybody choosing a family means —
                // bold is synthesised from it anyway, see `open_face`.
                let regular = font
                    .face_style_name()
                    .is_none_or(|s| s.eq_ignore_ascii_case("regular"));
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
fn ttf() -> anyhow::Result<&'static Sdl3TtfContext> {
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

/// FNV-1a's constants, and tags that keep one kind of draw call from colliding
/// with another. A glyph's tag carries the code point in its low bits — every
/// scalar value is below `TAG_GLYPH`, so the xor cannot reach the tag above it.
const FNV_SEED: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
const TAG_GLYPH: u64 = 1 << 24;
const TAG_FRAME: u64 = 1 << 25;
const TAG_CLEAR: u64 = 1 << 26;
const TAG_FILL: u64 = 1 << 27;
const TAG_CLIP: u64 = 1 << 28;
const TAG_SCENE: u64 = 1 << 30;

/// Two coordinates in one word, so a draw call is four folds rather than six.
#[inline]
fn pack(a: i32, b: i32) -> u64 {
    (u64::from(a as u32) << 32) | u64::from(b as u32)
}

#[inline]
fn bits(c: Color) -> u64 {
    u64::from(u32::from_be_bytes([c.r, c.g, c.b, c.a]))
}

/// How much to darken glyph stems. 1.0 is off; higher is heavier.
///
/// FreeType hands back linear coverage, and blending that straight onto a dark
/// background is what makes light-on-dark text look thin and washed out next to
/// the same font in a native macOS application. CoreText applies a gamma to the
/// coverage before blending — this is that, and it is the single biggest reason
/// text here did not look like text in Emacs.
const STEM_GAMMA: f32 = 1.45;

/// `None` when the font has no glyph for `c` — cached so we don't retry it.
fn glyph_texture(
    textures: &'static TextureCreator<WindowContext>,
    font: &Font,
    c: char,
) -> Option<(Texture<'static>, u32, u32)> {
    // Render as a one-char *string* rather than via `render_char`: the string
    // path applies the glyph's left bearing for us, so blitting at the cell
    // origin lines up.
    let mut buf = [0u8; 4];
    let surface = font.render(c.encode_utf8(&mut buf)).blended(Color::WHITE).ok()?;
    // A known layout to walk: `blended` picks its own, and the alpha byte is
    // not in the same place in all of them.
    let mut surface = surface.convert_format(PixelFormat::ARGB8888).ok()?;
    darken_stems(&mut surface);

    let mut tex = textures.create_texture_from_surface(&surface).ok()?;
    tex.set_blend_mode(BlendMode::Blend);
    Some((tex, surface.width(), surface.height()))
}

/// Upload an overlay bitmap. `None` records a failure so it is not retried on
/// every frame — the same contract [`glyph_texture`] has for a missing glyph.
///
/// `ABGR8888` is SDL's spelling of *byte order* `R G B A` on a little-endian
/// machine (it is what `SDL_PIXELFORMAT_RGBA32` expands to there), which is the
/// layout `zemacs_latex::Preview` documents. No `darken_stems`: dvipng already
/// antialiased against the colour it was given, and a gamma meant for a font
/// rasteriser's linear coverage would only smear an equation.
/// The alpha mask a rounded corner is cut with: a white disc of radius `r`,
/// centred in a `2r × 2r` square.
///
/// One texture holds all four corners, because the four corners of a rounded
/// box *are* the four quadrants of one circle — so `fill_rounded` blits four
/// sub-rects of this rather than needing four masks or a rotation the canvas
/// does not offer. White so that `set_color_mod` supplies the colour, exactly as
/// it does for a glyph; the shape lives in the alpha channel alone.
///
/// Coverage is the distance from the centre, clamped across one pixel: a pixel
/// whose centre is a full pixel inside the disc is opaque, one a full pixel
/// outside is clear, and the band between them ramps. Not an exact area
/// integral — the error is a fraction of one pixel on a curve four to eight
/// pixels long — and visibly better than the alternative, which is a staircase.
/// No [`darken_stems`]: that gamma is tuned for a font rasteriser's stem
/// coverage and would fatten a curve that is already the right weight.
fn corner_texture(
    textures: &'static TextureCreator<WindowContext>,
    r: i32,
) -> Option<Texture<'static>> {
    let side = (r * 2) as u32;
    let mut pixels = corner_mask(r);
    let surface = Surface::from_data(&mut pixels, side, side, side * 4, PixelFormat::ABGR8888).ok()?;
    let mut tex = textures.create_texture_from_surface(&surface).ok()?;
    tex.set_blend_mode(BlendMode::Blend);
    Some(tex)
}

/// The pixels of [`corner_texture`], as `RGBA` rows of a `2r × 2r` square.
///
/// Split out from the upload so it can be tested: a mask whose quadrants come
/// out mirrored uploads perfectly happily and draws a panel with four bites
/// taken out of it, which is a bug you can only find by looking at a screen —
/// and only if you happen to have a panel on it.
fn corner_mask(r: i32) -> Vec<u8> {
    let side = (r * 2) as u32;
    let mut pixels = vec![0u8; (side * side * 4) as usize];
    let rf = r as f32;
    for py in 0..side {
        for px in 0..side {
            // Pixel *centres*, which is what puts the disc's edge between
            // samples rather than on one and keeps the ramp symmetric.
            let (dx, dy) = (px as f32 + 0.5 - rf, py as f32 + 0.5 - rf);
            let coverage = (rf - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            let i = ((py * side + px) * 4) as usize;
            pixels[i] = 255;
            pixels[i + 1] = 255;
            pixels[i + 2] = 255;
            pixels[i + 3] = (coverage * 255.0).round() as u8;
        }
    }
    pixels
}

fn image_texture(
    textures: &'static TextureCreator<WindowContext>,
    image: &zemacs_core::Image,
) -> Option<Texture<'static>> {
    // `Surface::from_data` borrows, and it wants `&mut` even to read — the copy
    // is one frame's worth of pixels once per image, never per frame.
    let mut pixels = image.rgba.clone();
    let surface = Surface::from_data(
        &mut pixels,
        image.width,
        image.height,
        image.width * 4,
        PixelFormat::ABGR8888,
    )
    .ok()?;
    let mut tex = textures.create_texture_from_surface(&surface).ok()?;
    tex.set_blend_mode(BlendMode::Blend);
    Some(tex)
}

/// Drop the textures for bitmaps core no longer holds.
///
/// The counterpart of [`image_texture`], and the whole of the cache's eviction:
/// core owns the pixels, so core owns the answer to "is this id still a thing",
/// and this asks rather than re-deriving it. That is not tidiness. Core keeps a
/// bitmap alive from three separate roots — a buffer's overlays, a buffer's
/// *scene*, and the dashboard's logo — and any retain written here from a
/// narrower reading of "live" would be *stricter* than core's and would throw
/// away a texture whose bitmap is still on screen. The failure is not a crash:
/// the image simply stops being drawn, which is `Editor::prune_images`'s own
/// warning inherited one crate downstream. So there is exactly one predicate,
/// and it is core's.
///
/// Safe to run whenever, because a cache entry is only ever reachable *through*
/// core: every [`Renderer::blit_image`] caller gets its `&Image` out of
/// `editor.image`, so an id core has dropped can no longer be drawn and its
/// texture is unreachable VRAM. Once a frame is soon enough — a texture outlives
/// its bitmap by at most one frame — and a hash lookup per cached image against
/// a frame that is already uploading and blitting them does not show up.
fn evict_images(cache: &mut HashMap<ImageId, Option<Texture<'static>>>, editor: &Editor) {
    cache.retain(|id, _| editor.has_image(*id));
}

/// Apply [`STEM_GAMMA`] to a glyph's coverage.
///
/// Done once per glyph, on the way into the cache, so this costs nothing per
/// frame. Fully opaque and fully transparent pixels are already correct and are
/// left alone; it is the partial coverage along a stem's edge that is too light.
fn darken_stems(surface: &mut Surface) {
    // A 256-entry table beats a `powf` per pixel, and a glyph is thousands of
    // pixels.
    static CURVE: OnceLock<[u8; 256]> = OnceLock::new();
    let curve = CURVE.get_or_init(|| {
        let mut table = [0u8; 256];
        for (i, slot) in table.iter_mut().enumerate() {
            let linear = i as f32 / 255.0;
            *slot = (linear.powf(1.0 / STEM_GAMMA) * 255.0).round() as u8;
        }
        table
    });
    let _ = surface.with_lock_mut(|pixels: &mut [u8]| {
        // ARGB8888 is little-endian in memory, so the alpha byte is the last of
        // each four.
        for pixel in pixels.chunks_exact_mut(4) {
            pixel[3] = curve[pixel[3] as usize];
        }
    });
}

fn metrics(font: &Font) -> (i32, i32) {
    let cell_w = font
        .find_glyph_metrics('M')
        .map(|m| m.advance)
        .or_else(|| font.size_of_char('M').ok().map(|(w, _)| w as i32))
        .unwrap_or(8)
        .max(1);
    (cell_w, font.recommended_line_spacing().max(1))
}

/// Retina windows report a drawable larger than the window; render at that
/// scale so text is sharp instead of upscaled.
fn dpi_scale(canvas: &WindowCanvas) -> f32 {
    let win = canvas.window();
    let (logical, _) = win.size();
    let (drawable, _) = win.size_in_pixels();
    if logical == 0 {
        1.0
    } else {
        (drawable as f32 / logical as f32).max(1.0)
    }
}

fn scale_point_size(font_size: f32, scale: f32) -> u16 {
    (font_size * scale).round().clamp(4.0, 400.0) as u16
}

fn find_font() -> anyhow::Result<PathBuf> {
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
    FONT_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "no monospace font found. Tried:\n  {}\nSet $ZEMACS_FONT to a .ttf/.ttc to override.",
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
fn find_prose_font() -> anyhow::Result<Option<PathBuf>> {
    if let Some(p) = std::env::var_os("ZEMACS_PROSE_FONT") {
        let p = PathBuf::from(p);
        anyhow::ensure!(p.is_file(), "$ZEMACS_PROSE_FONT is not a file: {}", p.display());
        return Ok(Some(p));
    }
    Ok(PROSE_CANDIDATES.iter().map(PathBuf::from).find(|p| p.is_file()))
}

/// Every [`SYMBOL_CANDIDATES`] file this box has, in the order they are named.
///
/// `find` in the other two finders and `filter` here, which is that list's
/// "chain, not candidates" spent. No error and no `Option`: an empty chain is a
/// box with none of them, and that is the picture there was before any of this
/// existed rather than a reason to refuse to start.
fn find_symbol_fonts() -> Vec<PathBuf> {
    SYMBOL_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .collect()
}

/// The first face in `paths` with a glyph for `c`, opened at `point_size` if it
/// was not already, or `None` when the chain has run out.
///
/// The chain is walked with [`Font::find_glyph`] and not by rasterising and
/// looking at the result, because **SDL_ttf does not refuse a character the font
/// has no glyph for**: it rasterises `.notdef` and hands back a perfectly valid
/// surface with a tofu box in it. That is what [`glyph_texture`]'s `None`
/// really means — an upload that failed — and reading it as "no such glyph" is
/// the mistake that made this bug invisible for as long as it was. `find_glyph`
/// is the only honest question, and it is the same one [`substituted`] asks one
/// screenful up.
///
/// Two passes over the chain rather than one, because a `&mut` taken inside the
/// search cannot outlive it: the first opens faces until one has the glyph, the
/// second goes back for it. The cost is a second hash lookup on a path that has
/// already opened a font file.
fn symbol_face<'a>(
    cache: &'a mut HashMap<(usize, u16), Option<Face>>,
    paths: &[PathBuf],
    point_size: u16,
    c: char,
) -> Option<&'a mut Face> {
    // Style zero: see [`Renderer::symbols`] for why a symbol face is opened
    // upright and unemboldened whatever the run around it asked for.
    let key = FaceKey { point_size, style: 0 };
    let found = (0..paths.len()).find(|&i| {
        cache
            .entry((i, point_size))
            .or_insert_with(|| open_face(&paths[i], key).ok())
            .as_ref()
            .is_some_and(|face| face.font.find_glyph(c).is_some())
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

// --- pure layout helpers (unit-tested; no window required) -----------------

fn rgb(c: [f32; 3]) -> Color {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::RGB(b(c[0]), b(c[1]), b(c[2]))
}

/// `rgb` with an alpha channel, for the scrim behind a popup. The canvas is in
/// `BlendMode::Blend`, so this is the only translucent thing in the renderer.
fn rgba(c: [f32; 3], a: u8) -> Color {
    let Color { r, g, b, .. } = rgb(c);
    Color::RGBA(r, g, b, a)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// A pixel rectangle. Not `sdl3::rect::Rect`: that one stores its size
/// unsigned, and every bit of layout below wants to subtract freely and clamp
/// once at the end. [`Renderer::fill`] drops non-positive rects anyway.
///
/// Structurally identical to [`zemacs_core::Rect`], which is the layout's
/// currency; [`area_of`] and [`area_rect`] convert. Keeping the local type
/// means the popup and bevel maths below stay untouched by the window tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

fn area_of(r: zemacs_core::Rect) -> Area {
    Area {
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
    }
}

fn area_rect(a: Area) -> zemacs_core::Rect {
    zemacs_core::Rect::new(a.x, a.y, a.w, a.h)
}

/// A logical (mouse) coordinate in drawable pixels. See
/// [`Renderer::to_pixels`]; split out so it is testable without a window.
fn scale_point(scale: f32, x: i32, y: i32) -> (i32, i32) {
    let at = |v: i32| (v as f32 * scale).round() as i32;
    (at(x), at(y))
}

/// The text rectangle inside a pane: everything above its modeline, inset by
/// [`PAD`] and, when `measure` is positive, narrowed to that many pixels and
/// centred in what is left.
///
/// Returned as the *text* rectangle rather than the whole remainder so the row
/// count and the drawing loop cannot disagree about the inset.
///
/// **The measure is applied here and nowhere else**, and that is the whole
/// design of it. `visible_cols`, the wrap points, the block cursor, the
/// relative gutter and the click-to-offset map in [`offset_at`] all take their
/// geometry from this rectangle, so narrowing it moves every one of them
/// together. Centring by shifting the glyphs at draw time instead would have
/// left the mouse and the wrap points reading the pane's full width — which is
/// the bug `olivetti-mode` spent years having.
///
/// The modeline is deliberately *not* narrowed: it belongs to the window rather
/// than to the page, and a status bar floating in the middle of a pane reads as
/// a second document rather than as a frame around the first.
fn doc_rect(pane: Area, status_h: i32, measure: i32) -> Area {
    let modeline = modeline_rect(pane, status_h);
    let avail = (pane.w - 2 * PAD).max(0);
    // A measure wider than the pane is not an error and must not become a
    // negative inset — it simply means the pane is the narrower constraint.
    let w = match measure {
        m if m > 0 => m.min(avail),
        _ => avail,
    };
    Area {
        x: pane.x + PAD + (avail - w) / 2,
        y: pane.y + PAD,
        w,
        h: (pane.h.max(0) - modeline.h - PAD).max(0),
    }
}

/// How many whole cells fit in the document area of `pane` — the arithmetic
/// behind [`Renderer::terminal_grid`], as a free function so it can be tested
/// against [`doc_rect`] without a window to open.
///
/// `measure` is 0 because [`Renderer::draw_terminal`] is called with 0: a
/// terminal is a grid the child owns, so `text-width` does not narrow it the
/// way it narrows a document.
fn terminal_grid(cell_w: i32, line_h: i32, set: &Settings, pane: Area) -> (usize, usize) {
    let doc = doc_rect(pane, modeline_h(line_h, set), 0);
    let cols = (doc.w / cell_w.max(1)).max(1) as usize;
    let rows = (doc.h / line_h.max(1)).max(1) as usize;
    (cols, rows)
}

/// The measure in pixels, from the columns this *buffer* is held to and the
/// font's cell.
///
/// Columns rather than pixels is the setting's whole point — see
/// [`Settings::text_width`] — so this is the one place the two units meet, and
/// every caller of [`doc_rect`] that draws a *document* goes through it.
///
/// The buffer's own measure wins over the editor's, exactly as `gutter_w` takes
/// the buffer's own gutter: a measure is drawn per *pane*, and two panes
/// routinely show different kinds of thing. Reading only the setting here is
/// what made focusing a terminal in a split un-centre the org document beside
/// it — nothing about that pane had changed but the one global number it was
/// measured by. See [`Buffer::text_width`].
fn measure_px(buf: &Buffer, set: &Settings, cell_w: i32) -> i32 {
    buf.text_width.unwrap_or(set.text_width) as i32 * cell_w.max(1)
}

/// Colour runs for one candidate row, as `(start, end, kind)` in **char**
/// offsets into the row as drawn. Empty means "nothing to say about this one",
/// and the row is drawn flat.
///
/// The interesting case is `consult-line`, and it is interesting because it
/// costs nothing: those candidates are lines of a buffer that is *already*
/// highlighted, so a row is one of that buffer's lines shifted right by the
/// width of the number in front of it. No parser runs, no grammar is loaded,
/// and the colours in the popup are by construction the same ones the text has
/// behind it — which is the point. Re-highlighting each visible row per
/// keystroke would have been a tree-sitter parse per row per frame, and it
/// would have got single lines torn out of context wrong besides.
///
/// A grep hit comes from a file nobody has opened, so there are no spans to
/// borrow and this colours the structure instead — path, line number, text —
/// which is what `consult-ripgrep` itself shows and most of what the eye is
/// using to scan the list anyway.
///
/// ponytail: a grep hit's *code* stays the row colour. Highlighting it would
/// mean this crate depending on tree-sitter, which the layering deliberately
/// avoids (see the note on [`Span`] in core). The upgrade path, if it ever
/// matters, is for the app — which already links the highlighter — to attach
/// spans to the candidates it pushes.
fn candidate_runs(
    editor: &Editor,
    p: &zemacs_core::Prompt,
    item: usize,
    shown: &str,
) -> Vec<(usize, usize, HlKind)> {
    match p.kind {
        zemacs_core::PromptKind::Line => {
            let buf = &editor.buffer;
            if item >= buf.len_lines() {
                return Vec::new();
            }
            let (start, end) = (buf.line_start(item), buf.line_end(item));
            // The number in front is chrome, not content — dimmed, the same
            // way the document's own gutter is.
            let mut runs = vec![(0, p.prefix, HlKind::Comment)];
            runs.extend(
                buf.highlights
                    .iter()
                    .filter(|s| s.end > start && s.start < end)
                    .map(|s| {
                        (
                            s.start.max(start) - start + p.prefix,
                            s.end.min(end) - start + p.prefix,
                            s.kind,
                        )
                    }),
            );
            runs
        }
        // `path:line:text`, split from the left twice — the same two colons
        // the app splits on to open the hit, so what reads as a path is what
        // will be opened as one.
        zemacs_core::PromptKind::Grep => {
            let mut colons = shown
                .chars()
                .enumerate()
                .filter(|&(_, c)| c == ':')
                .map(|(i, _)| i);
            match (colons.next(), colons.next()) {
                (Some(a), Some(b)) => vec![
                    (0, a, HlKind::Function),
                    (a, a + 1, HlKind::Punctuation),
                    (a + 1, b, HlKind::Number),
                    (b, b + 1, HlKind::Punctuation),
                ],
                _ => Vec::new(),
            }
        }
        // The mode after the name is chrome, the same way the `Line` prompt's
        // numbers are — dimmed, so the eye reads a column of buffer names and
        // only glances right. The gap is the last run of spaces, which is where
        // the padding core added ends; a truncated row simply loses the tail and
        // falls back to one colour.
        zemacs_core::PromptKind::Buffer => match shown.rfind("  ") {
            Some(i) => vec![(
                shown[..i].chars().count(),
                shown.chars().count(),
                HlKind::Comment,
            )],
            None => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// The pane facts a row count needs and a `Buffer` cannot carry: the em box
/// this pane measures in, and the editor the bitmaps live in.
///
/// One struct rather than three more arguments on each of [`offset_at`],
/// [`visible_lines`] and [`line_rows`], because all three want the *same*
/// three and a pane that handed one of them a different set is precisely the
/// disagreement this bundle exists to make impossible. It is a parameter list,
/// not an abstraction: no methods, `Copy`, and every field is read exactly
/// once.
///
/// `cell_w` and `line_h` are this pane's own — a zoomed window measures in
/// bigger ones — while `ascent` is the body's, which is what
/// [`Renderer::draw_document`] has always passed [`image_rows`]. ponytail: so
/// in a *zoomed* pane the rows an image claims are counted against a taller row
/// and a shorter ascent than [`Renderer::draw_image`] then places it with.
/// Ceiling: a LaTeX preview in a window somebody has zoomed, a row too tall.
/// Upgrade path: a per-pane ascent, which means asking the face cache for the
/// zoomed body face rather than reading `self.ascent`.
#[derive(Clone, Copy)]
struct Metrics<'a> {
    editor: &'a Editor,
    cell_w: i32,
    line_h: i32,
    ascent: i32,
}

/// The buffer offset a pixel in `pane` points at.
///
/// The pure half of [`Renderer::click_target`], split out so it can be tested
/// against a real buffer without opening a window — the wrapped, folded and
/// wide-character cases are exactly the ones worth a test and exactly the ones
/// a hand-run of the app is worst at checking.
///
/// The loop is the drawing loop's twin and has to stay one: rows are spent on
/// lines in the same order, a folded line is skipped without spending a row,
/// a wrapped line spends the same number the draw pass gives it, and a line
/// carrying a tall image spends the rows that image claimed. Anything else and
/// the click lands on a character other than the one under the pointer — which
/// is what it did under every display equation in the file, by one row per row
/// the bitmap had grown its line by.
#[allow(clippy::too_many_arguments)]
fn offset_at(
    m: Metrics,
    buf: &Buffer,
    win: &Window,
    set: &Settings,
    pane: Area,
    status_h: i32,
    x: i32,
    y: i32,
) -> usize {
    let (cell_w, line_h) = (m.cell_w, m.line_h);
    let doc = doc_rect(pane, status_h, measure_px(buf, set, cell_w));
    let gutter = gutter_w(buf, set, cell_w);
    let text_w = doc.w - gutter;
    let wrap = zemacs_core::wraps(buf, set);
    let rows = doc_lines(pane, status_h, line_h);

    // Clamped rather than rejected: a click in the gutter means column zero of
    // that row, and one past the right edge means end of line — both are what
    // every other editor does with the same gesture.
    //
    // A *pixel* offset rather than a column, because which column that is now
    // depends on the line: a heading's cells are wider than the body's and its
    // prefix has already eaten some of the front. Divided per line below.
    let want_row = ((y - doc.y).max(0) / line_h.max(1)) as usize;
    let want_x = (x - doc.x - gutter).max(0);

    let (mut row, mut line) = (0usize, win.scroll);
    while row < rows && line < buf.len_lines() {
        let start = buf.line_start(line);
        if fold_hiding(buf.overlays(), start).is_some() {
            line += 1; // spans a line, occupies no row — as in the draw loop
            continue;
        }
        let b = line_box(
            &line_style(buf.overlays(), start, start + buf.line_len(line)),
            text_w,
            cell_w,
        );
        let cells = line_cells(buf, line, set.tab_width);
        let breaks = if wrap {
            wrap_breaks(&cells, b.cols)
        } else {
            vec![0]
        };
        let visual = breaks.len();
        let height = (visual * b.tall).max(image_tall(m, buf, line));
        if want_row < row + height {
            // Clamped at `cols` on the right, and it is the margin outside a
            // centred measure that made it matter: without it, a pointer out in
            // the white space answered whatever character the *untruncated* line
            // has that far along — a character nothing on screen is showing.
            // `cols` and not `cols - 1` so that "one cell past the last
            // character", where the cursor may legitimately sit at end of line,
            // still lands there.
            let want_col = (((want_x - b.indent).max(0) / b.cw.max(1)) as usize).min(b.cols);
            // The cell the pointer is over, then the *source* character that
            // cell was expanded from: a tab is one character across several
            // cells and 漢 is one character across two, so this last step is
            // the whole reason clicking a wide glyph lands on it rather than
            // beside it.
            //
            // Clamped to the visual rows the line's *text* has, which only bites
            // on the rows an image grew the line by: those hold no characters at
            // all — the draw loop stops at `drawn_rows` — so a pointer in the
            // white space beside a display equation belongs on the row the
            // equation's own source is on rather than one line past it.
            let vr = ((want_row - row) / b.tall.max(1)).min(visual - 1);
            // The row's own range, as the draw loop has it, and not `vr * cols`:
            // word wrap moves a word down whole, so a row can end short of the
            // edge, and counting in whole rows put every click on a
            // continuation row late by the slack of the rows above — a word or
            // two into the paragraph.
            let (rs, re) = wrap_row_range(&breaks, vr, cells.len());
            let cell = rs + want_col;
            let src = match cells.get(cell) {
                Some(&(_, i)) if cell < re => i,
                // In the empty end of a row the paragraph continues past: that
                // row's last character, not the next row's cell in the column.
                _ if re < cells.len() && re > rs => cells[re - 1].1,
                // Past the end of the line: the position after the last
                // character, which is where the cursor may sit and no further.
                _ => cells.last().map_or(0, |&(_, i)| i + 1),
            };
            return start + src;
        }
        row += height;
        line += 1;
    }
    // Below the last line. Emacs puts point at the end of the buffer, and so
    // does a click in the empty space under a short file.
    buf.len_chars()
}

/// Buffer lines worth `rows` display rows, up (`rows < 0`) or down from `scroll`.
///
/// The arithmetic half of [`Renderer::scroll_step`], split out because it is the
/// half with the sign in it and the half that needs no window open. `rows_of`
/// answers how many display rows a buffer line occupies — zero for a folded one,
/// which is why the count is of *lines* and [`lines_in_rows`] is where that is
/// written down.
///
/// **Never zero**, and both directions. A notch that moved nothing would make
/// the wheel dead against a single line taller than the step — a display
/// equation, a 1.5× heading, a paragraph wrapped past three rows — which is the
/// failure mode this whole conversion exists to avoid.
fn scroll_lines_for_rows(
    rows_of: impl Fn(usize) -> usize,
    scroll: usize,
    len_lines: usize,
    rows: i32,
) -> i32 {
    let want = rows.unsigned_abs() as usize;
    let n = match rows < 0 {
        true => lines_in_rows((0..scroll).rev().map(rows_of), None, want),
        false => lines_in_rows((scroll..len_lines).map(rows_of), None, want),
    };
    let n = n.max(1) as i32;
    if rows < 0 {
        -n
    } else {
        n
    }
}

/// The segment of an expanded modeline covering cell `col`, as (template, text).
///
/// The picking half of [`Renderer::modeline_click`], split out because it is the
/// half with an off-by-one in it and the half that needs no window open. Its
/// arithmetic is [`Renderer::draw_segments`]' twice over, so the two are read
/// side by side: the left group runs from column zero with whatever the right
/// group left it, the right group is placed from the far edge inwards, and both
/// stop when their budget runs out.
///
/// The right group is dropped **whole** when the pane cannot hold it beside the
/// left one, which is what the draw loop does — half a percentage is worse than
/// none — so on a narrow pane there is nothing over there to click either.
#[allow(clippy::type_complexity)]
fn modeline_segment_at<'a>(
    left: &[(&'a str, modeline::Segment)],
    right: &[(&'a str, modeline::Segment)],
    cols: usize,
    col: usize,
) -> Option<(&'a str, String)> {
    let pick = |group: &[(&'a str, modeline::Segment)], start: usize, budget: usize| {
        let mut at = start;
        let mut room = budget;
        for (template, seg) in group {
            // `min` and not the raw width, because a segment running off the end
            // of its budget is *truncated* on screen and only the part actually
            // drawn is clickable.
            let w = str_cells(&seg.text).min(room);
            if w == 0 {
                continue;
            }
            if (at..at + w).contains(&col) {
                return Some((*template, seg.text.clone()));
            }
            at += w;
            room -= w;
        }
        None
    };
    let right_cols: usize = right.iter().map(|(_, s)| str_cells(&s.text)).sum();
    pick(left, 0, cols.saturating_sub(right_cols + 1)).or_else(|| {
        (right_cols + 1 <= cols)
            .then(|| pick(right, cols - right_cols, right_cols))
            .flatten()
    })
}

/// Document lines that fit in a pane — the window's `viewport_lines`.
///
/// Zero for a pane too short to show one: the modeline is still drawn, the text
/// just has nowhere to go. Core clamps this with `.max(1)` wherever it divides
/// by it, so an honest zero is safe and a lie about one row is not.
fn doc_lines(pane: Area, status_h: i32, line_h: i32) -> usize {
    // No measure: it only ever insets horizontally, and this is a question
    // about height. Passing one would be an invitation to believe otherwise.
    (doc_rect(pane, status_h, 0).h / line_h.max(1)).max(0) as usize
}

/// Whole columns that fit in `w` pixels. Long lines are cut here rather than
/// drawn and clipped, so a 10k-character line costs one pane's worth of blits.
fn visible_cols(w: i32, cell_w: i32) -> usize {
    (w.max(0) / cell_w.max(1)) as usize
}

/// (line, column) of an arbitrary char offset. `Buffer::cursor_line_col` reads
/// the buffer's own cursor, which is only the *focused* window's.
fn line_col(buf: &Buffer, cursor: usize) -> (usize, usize) {
    let c = cursor.min(buf.len_chars());
    let line = buf.text.char_to_line(c);
    (line, c - buf.line_start(line))
}

// --- modeline appearance ---------------------------------------------------
//
// Every knob Emacs exposes on `mode-line` lives behind one of the functions
// below, so wiring a real setting to it later is a one-line change to the
// body. None of them are customisable *today*: the only paths from Lisp into
// the renderer are `Settings` (font size, fg/bg, line numbers, tab width,
// completion style) and `EditorCommand::SetSyntaxColor`, whose face names come
// from `HlKind::from_name` — and there is no modeline face in `HlKind`. So
// these read what exists and derive the rest.

/// Width of the modeline's 3D border in pixels — Emacs's `:box :line-width`.
/// Positive raises the strip, negative sinks it (see [`bevel`]), 0 is flat.
///
/// Set from Lisp with `(set-modeline-relief n)`.
fn relief(settings: &Settings) -> i32 {
    settings.modeline_relief
}

/// Vertical breathing room around the modeline's text, on top of the glyph
/// height and the box. `(set-modeline-pad n)`.
fn modeline_pad(settings: &Settings) -> i32 {
    settings.modeline_pad
}

/// The strip's own background. Derived from the theme rather than fixed, so it
/// stays a *lighter shade of the buffer* on a light theme instead of turning
/// into a grey bar — and so the bevel shades below have something to push off.
///
/// The derived shade is the *fallback*: `(set-syntax-color "modeline" r g b)`
/// overrides it, and leaving it unset keeps the strip tracking the theme.
fn modeline_bg(editor: &Editor, is_active: bool) -> [f32; 3] {
    let (kind, t) = if is_active {
        (HlKind::Modeline, 0.14)
    } else {
        (HlKind::ModelineInactive, 0.06)
    };
    let derived = mix(editor.settings.background, editor.settings.foreground, t);
    editor.theme.color(kind, derived)
}

/// Text colour on the strip. Inactive windows get a dimmer label, which is most
/// of what separates them at a glance. `"modeline-text"` overrides it.
///
/// Both bars, which it did not used to be: the face was consulted when active
/// and ignored when not, so a theme could colour the focused strip and watch
/// every other one stay a grey it had not chosen. Dimming is the *relationship*
/// between the two bars, not a licence to pick the second colour — so an
/// inactive strip is now the theme's own text sunk 45% of the way back into the
/// bar it sits on, which keeps the contrast the derived pair had and keeps the
/// hue the theme asked for.
fn modeline_fg(editor: &Editor, is_active: bool) -> [f32; 3] {
    let derived = mix(
        editor.settings.background,
        editor.settings.foreground,
        if is_active { 0.92 } else { 0.55 },
    );
    let text = editor.theme.color(HlKind::ModelineText, derived);
    match is_active {
        true => text,
        false => mix(modeline_bg(editor, false), text, 0.55),
    }
}

/// The colour the *editor's own* chrome accents with: the bar down the side of
/// a selected completion row, an LSP kind chip, the dashboard's rule, the arrow
/// at the end of a truncated line.
///
/// Every one of those reached for `HlKind::Function` before this existed, and
/// it mostly worked — a function name is the accent colour in a good many
/// themes — but "mostly" was doing real work there, and in the themes where it
/// was wrong there was nothing to say so with. `accent` is the theme saying
/// which colour it meant, and `function` stays the fallback because that is
/// what every theme shipped before today was implicitly choosing.
fn accent(editor: &Editor) -> [f32; 3] {
    let function = editor
        .theme
        .color(HlKind::Function, editor.settings.foreground);
    editor.theme.color(HlKind::Accent, function)
}

/// The fill of a floating panel — completion, corfu, which-key, the context
/// menu, a tooltip.
///
/// One face for surfaces that used to mix their own shade five different ways
/// (0.07, 0.09, 0.11, 0.13), and `elevation` is what is left of that: a panel
/// stacked on top of another panel still has to be told apart from it, so the
/// ratio survives as a nudge *relative to the base* rather than as five
/// unrelated constants. A theme sets `popup` once and the whole stack moves
/// with it.
fn popup_bg(editor: &Editor, elevation: f32) -> [f32; 3] {
    let bg = editor.settings.background;
    let base = editor.theme.color(HlKind::Popup, mix(bg, editor.settings.foreground, 0.07));
    mix(base, editor.settings.foreground, elevation)
}

/// The 1px stroke around a panel. `t` is how much of the accent is in it: a
/// panel that is the thing you are looking at gets more, a tooltip that is
/// merely explaining something gets none.
fn popup_border(editor: &Editor, t: f32) -> [f32; 3] {
    let derived = mix(editor.settings.background, accent(editor), t);
    editor.theme.color(HlKind::PopupBorder, derived)
}

/// The lit edge: the strip's background pushed toward white.
///
/// Toward *white* rather than by a fixed amount, because a light theme's
/// modeline is already near the top of the range and adding a constant would
/// clip both edges to the same colour, flattening the bevel.
/// ponytail: hardcoded; wants a settable highlight shade.
fn highlight_shade(base: [f32; 3]) -> [f32; 3] {
    mix(base, [1.0; 3], 0.40)
}

/// The shadowed edge — [`highlight_shade`] toward black, and deliberately the
/// stronger of the two: a shadow that is weaker than its highlight reads as
/// glow rather than depth. ponytail: hardcoded; wants a settable shadow shade.
fn shadow_shade(base: [f32; 3]) -> [f32; 3] {
    mix(base, [0.0; 3], 0.50)
}

/// The bar between two panes. Pushed further toward the foreground than either
/// modeline shade (0.14 active, 0.06 idle) so it reads as a seam rather than as
/// more chrome, and derived from the theme for the same reason [`modeline_bg`]
/// is — on a light theme a fixed grey would be the darkest thing on screen.
///
/// Settable now, by the upgrade path the note that used to be here named: the
/// `divider` face, with the old ratio as its fallback.
/// The modeline strip a run of segments is being drawn onto, for the segments
/// that need to know.
///
/// Only the filled ones do: a pill paints its face as a block and knocks its
/// text out to whatever is underneath, so it needs the bar's colour and the
/// bar's vertical extent — neither of which a segment can work out from the `x`
/// and `y` it is handed, since `y` has already been centred in a box whose
/// height nobody passed down.
///
/// Carried as one value rather than three more arguments because the three are
/// one fact, and because a `Copy` struct can be handed to both the left group
/// and the right group without either being able to change it.
#[derive(Clone, Copy)]
struct Strip {
    ground: Color,
    y: i32,
    h: i32,
}

fn divider_shade(editor: &Editor) -> [f32; 3] {
    let settings = &editor.settings;
    let derived = mix(settings.background, settings.foreground, 0.22);
    editor.theme.color(HlKind::Divider, derived)
}

/// Total height of a modeline: one text line, its padding, and the box on both
/// edges. The relief is *added* rather than eaten out of the text row, matching
/// Emacs, where a wider `:box` makes the mode line taller.
fn modeline_h(line_h: i32, settings: &Settings) -> i32 {
    line_h + modeline_pad(settings) + 2 * relief(settings).abs()
}

/// The modeline strip inside `area`: full width, hugging the bottom edge.
///
/// Clamped to `area`, so a window too short for a modeline gets a shorter one
/// (possibly empty) rather than a rectangle with a negative height or a `y`
/// hanging off the top of its own window.
fn modeline_rect(area: Area, h: i32) -> Area {
    let avail = area.h.max(0);
    let h = h.clamp(0, avail);
    Area {
        x: area.x,
        y: area.y + avail - h,
        w: area.w.max(0),
        h,
    }
}

/// Bevel width actually used for `rect` — the requested relief, clamped so the
/// facing edges of a very short or narrow strip cannot overlap and paint the
/// whole thing shadow-coloured.
fn bevel_width(rect: Area, relief: i32) -> i32 {
    relief.abs().min(rect.w.max(0) / 2).min(rect.h.max(0) / 2)
}

/// The four edges of `rect`'s 3D border as `(edge, is_highlight)`, for a relief
/// of `relief` pixels. Empty when the relief is 0 or the rect is too small to
/// hold one.
///
/// Positive relief lights the top and left and shadows the bottom and right —
/// a surface tilted toward a light source above and to the left, i.e. raised.
/// Negative swaps them, which is the same surface tilted away: pressed in.
/// Emacs's `:box` `:line-width` has exactly this sign convention.
fn bevel(rect: Area, relief: i32) -> Vec<(Area, bool)> {
    let n = bevel_width(rect, relief);
    if n == 0 {
        return Vec::new();
    }
    let lit = relief > 0;
    vec![
        (Area { h: n, ..rect }, lit),                                  // top
        (Area { y: rect.y + rect.h - n, h: n, ..rect }, !lit),         // bottom
        (Area { w: n, ..rect }, lit),                                  // left
        (Area { x: rect.x + rect.w - n, w: n, ..rect }, !lit),         // right
    ]
}

/// Where a completion popup goes, in pixels, plus the number of candidate rows
/// it was actually sized for — which is the requested count only when the
/// window was tall enough for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Popup {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    rows: usize,
}

/// Everything in a bottom panel that is not a candidate row: padding above and
/// below, and the input line.
fn bottom_chrome_h(line_h: i32) -> i32 {
    2 * PADV + line_h
}

/// Everything in a centered box that is not a candidate row: the title line,
/// the input line, two 1px rules and the padding around all of it.
fn center_chrome_h(line_h: i32) -> i32 {
    6 * PADV + 2 * line_h + 2
}

/// A full-width panel whose bottom edge is the top of the status strip and
/// which grows upward — `consult`/`vertico`.
///
/// One document line is deliberately kept visible above it, so the panel never
/// eats the whole window; when even that does not fit, `rows` clamps to 0 and
/// the panel degenerates to its input line rather than producing a negative
/// height.
fn bottom_popup(w: i32, h: i32, status_h: i32, line_h: i32, want: usize) -> Popup {
    let avail = (h - status_h).max(line_h);
    let chrome = bottom_chrome_h(line_h);
    let room = ((avail - line_h - chrome) / line_h).max(0) as usize;
    let rows = want.min(room);
    let box_h = (chrome + rows as i32 * line_h).min(avail);
    Popup {
        x: 0,
        y: avail - box_h,
        w,
        h: box_h,
        rows,
    }
}

/// A floating box, horizontally centered and sitting a third of the free space
/// down rather than half — `telescope.nvim`. Same clamping story as
/// [`bottom_popup`], with two document lines kept visible instead of one
/// because a box that touches both edges is not floating.
fn center_popup(w: i32, h: i32, status_h: i32, line_h: i32, cell_w: i32, want: usize) -> Popup {
    let box_w = (w * CENTER_PCT / 100)
        .clamp(CENTER_MIN_COLS * cell_w, CENTER_MAX_COLS * cell_w)
        .min(w - 2 * PAD)
        .max(cell_w);
    let avail = (h - status_h).max(line_h);
    let chrome = center_chrome_h(line_h);
    let room = ((avail - 2 * line_h - chrome) / line_h).max(0) as usize;
    let rows = want.min(room);
    let box_h = (chrome + rows as i32 * line_h).min(avail);
    Popup {
        x: ((w - box_w) / 2).max(0),
        y: (avail - box_h) / 3,
        w: box_w,
        h: box_h,
        rows,
    }
}

/// A box hanging off the caret, for the in-buffer completion popup.
///
/// Below the caret when the rows fit there and above it otherwise, which is the
/// only placement rule that survives a cursor on the last line of the pane —
/// the case a popup is most wanted in, since that is where you cannot see what
/// comes next. Never off the right edge, and never off the left: `x` is clamped
/// rather than the box narrowed, because a popup that changes width as you move
/// across a line reads as broken.
///
/// `rows` may come back smaller than `want` and may come back `0`, which the
/// caller draws as nothing at all. A one-row box shoved into a pane with no room
/// would cover the line being typed on.
fn point_popup(
    caret: Caret,
    w: i32,
    h: i32,
    status_h: i32,
    line_h: i32,
    widest: usize,
    want: usize,
) -> Popup {
    let cols = widest.clamp(1, POINT_POPUP_COLS);
    let box_w = (cols as i32 * caret.cw + 2 * PAD).min(w.max(1));
    let x = caret.x.min(w - box_w).max(0);

    let chrome = 2 * PADV;
    let bottom = (h - status_h).max(0);
    // Below: from the row after the caret's down to the status strip.
    let below_y = caret.y + caret.row_h;
    let below = ((bottom - below_y - chrome) / line_h).max(0) as usize;
    // Above: from the top of the pane's area up to the caret's own row, which
    // the box must not cover — you are reading the line you are typing on.
    let above = ((caret.y - chrome) / line_h).max(0) as usize;

    let rows = want.min(POPUP_ROWS).min(below.max(above));
    let box_h = chrome + rows as i32 * line_h;
    let y = if rows <= below {
        below_y
    } else {
        (caret.y - box_h).max(0)
    };
    Popup { x, y, w: box_w, h: box_h, rows }
}

/// Where a box hung off the pointer sits, clamped into the window.
///
/// Flipped rather than shoved when it would run off the bottom or the right: a
/// box whose top-left corner is the pointer is the convention, and near an edge
/// every platform hangs it the other way rather than sliding it out from under
/// your hand.
///
/// Shared by the two surfaces anchored to the pointer instead of to the
/// document — the right-click menu and the hover box — so the two cannot come to
/// disagree about what an edge does. A free function, like [`point_popup`], so
/// the geometry can be tested with no window open.
fn pointer_origin(at: (i32, i32), box_w: i32, box_h: i32, w: i32, h: i32) -> (i32, i32) {
    let (px, py) = at;
    (
        if px + box_w <= w { px } else { (px - box_w).max(0) },
        if py + box_h <= h { py } else { (py - box_h).max(0) },
    )
}

/// Where the right-click menu sits.
///
/// Shared by the drawing and the hit test rather than each doing the
/// arithmetic, which is the bug ("I clicked New Window and got a split") worth
/// designing out.
fn context_menu_box(menu: &ContextMenu, w: i32, h: i32, cell_w: i32, line_h: i32) -> Popup {
    let cols = menu.items.iter().map(|(l, _)| str_cells(l)).max().unwrap_or(0);
    let box_w = cols as i32 * cell_w + 2 * PAD;
    let box_h = 2 * PADV + menu.items.len() as i32 * line_h;
    let (x, y) = pointer_origin((menu.x, menu.y), box_w, box_h, w, h);
    Popup { x, y, w: box_w, h: box_h, rows: menu.items.len() }
}

/// Where the hover box sits, and how many of `rows` it was sized for.
///
/// Offset from the pointer by [`TOOLTIP_GAP`] rather than hung off it exactly,
/// which is the one place this differs from [`context_menu_box`] and is the
/// difference between the two gestures: you *aimed* at a menu, so its first row
/// belongs under your hand, and you did not aim at this — so it must not appear
/// beneath the cursor arrow that summoned it, where the arrow would sit on the
/// first word.
///
/// `rows` can come back short, and can come back `0`, which the caller draws as
/// nothing at all — a message longer than the window is clipped rather than
/// allowed to grow a box taller than what it is annotating.
fn tooltip_box(
    rows: &[String],
    at: (i32, i32),
    w: i32,
    h: i32,
    cell_w: i32,
    line_h: i32,
) -> Popup {
    let cols = rows.iter().map(|r| str_cells(r)).max().unwrap_or(0).max(1);
    let box_w = (cols as i32 * cell_w + 2 * PAD).min(w.max(1));
    let fits = ((h - 2 * PADV) / line_h.max(1)).max(0) as usize;
    let rows = rows.len().min(POPUP_ROWS).min(fits);
    let box_h = 2 * PADV + rows as i32 * line_h;
    let (x, y) = pointer_origin(
        (at.0 + TOOLTIP_GAP, at.1 + TOOLTIP_GAP),
        box_w,
        box_h,
        w,
        h,
    );
    Popup { x, y, w: box_w, h: box_h, rows }
}

/// Where the notice sits: its bottom-right corner [`NOTICE_MARGIN`] in from the
/// window's right edge and from the top of the bottom modeline, which it never
/// covers. `want` rows are asked for and at most [`NOTICE_ROWS`] are given —
/// fewer when the window is short, `0` when not even padding fits.
fn notice_box(
    widest: usize,
    want: usize,
    w: i32,
    h: i32,
    status_h: i32,
    cell_w: i32,
    line_h: i32,
) -> Popup {
    let box_w = (widest.clamp(1, NOTICE_COLS) as i32 * cell_w + 2 * PAD)
        .min((w - 2 * NOTICE_MARGIN).max(1));
    let bottom = h - status_h - NOTICE_MARGIN;
    let fits = ((bottom - NOTICE_MARGIN - 2 * PADV) / line_h.max(1)).max(0) as usize;
    let rows = want.min(NOTICE_ROWS).min(fits);
    let box_h = 2 * PADV + rows as i32 * line_h;
    Popup { x: (w - NOTICE_MARGIN - box_w).max(0), y: bottom - box_h, w: box_w, h: box_h, rows }
}

/// Widest the notice gets, in cells — [`TOOLTIP_COLS`]' argument about prose,
/// a little wider because an answer is paragraphs rather than a sentence.
const NOTICE_COLS: usize = 64;
/// Tallest it gets. A third of a laptop screen at the default size: enough to
/// read an answer in, short enough that the code you asked about stays visible.
const NOTICE_ROWS: usize = 14;
/// Gap between the notice and the window edge and modeline it sits against.
const NOTICE_MARGIN: i32 = 10;

/// `text` broken into rows of at most `cols` cells: on its own newlines first —
/// a server that sent two paragraphs meant two — and then on spaces.
///
/// A word longer than the box is **cut**, not allowed to widen it. That is most
/// of what a compiler puts in a diagnostic (a path, a mangled type), and a box
/// wider than the window has stopped floating over the code and started
/// replacing it — [`POINT_POPUP_COLS`]' argument, one surface along.
fn wrap_text(text: &str, cols: usize) -> Vec<String> {
    let cols = cols.max(1);
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut row = String::new();
        for word in para.split_whitespace() {
            let word = truncate(word, cols);
            if !row.is_empty() && str_cells(&row) + 1 + str_cells(&word) > cols {
                out.push(std::mem::take(&mut row));
            }
            if !row.is_empty() {
                row.push(' ');
            }
            row.push_str(&word);
        }
        // Pushed even when empty, so a blank line between paragraphs survives as
        // one — the only vertical punctuation a box with no headings has.
        out.push(row);
    }
    out
}

/// Widest a completion popup gets, in cells. A candidate is an identifier;
/// past this it is a signature, and a box wider than the code behind it has
/// stopped floating over the buffer and started replacing it.
const POINT_POPUP_COLS: usize = 48;

/// Cells the kind badge claims at the front of a candidate row: a letter and
/// the gap after it.
const KIND_COLS: usize = 3;

/// Width of the accent bar down the left of the selected row.
const SEL_BAR: i32 = 2;

/// Width of a popup's scroll thumb.
const SCROLLBAR_W: i32 = 2;

/// Widest the documentation box gets, in cells, and the gap between it and the
/// candidate list. Wider than the list on purpose — a docstring is prose and a
/// candidate is a word.
const DOC_POPUP_COLS: usize = 56;
const DOC_GAP: i32 = 6;

/// Widest the hover box gets, in cells. Wider than a candidate and narrower than
/// a docstring: a diagnostic is one sentence of prose, and a line of prose past
/// about this is measurably harder to read than the same words wrapped.
const TOOLTIP_COLS: usize = 60;

/// How far down and right of the pointer the hover box starts — clear of the
/// cursor arrow, which is roughly this tall and would otherwise sit on the first
/// word of the message it just asked for.
const TOOLTIP_GAP: i32 = 14;

/// One candidate, split into the three things drawn in three columns.
///
/// The wire form is `KIND \t LABEL \t DETAIL`, and every field after the first
/// missing one is empty — so `"foo"` is a bare label with no badge and no type,
/// which is what a caller that knows nothing about the columns produces. The
/// split is here rather than in the image because the columns are *aligned*,
/// and aligning them means measuring cells.
///
/// `KIND` is a face name ([`HlKind::from_name`]), not a colour and not a glyph:
/// the image says what a candidate *is* and the theme says what that looks
/// like, which is the same division as every span in the buffer.
struct Row<'a> {
    kind: HlKind,
    label: &'a str,
    detail: &'a str,
}

impl<'a> Row<'a> {
    fn parse(s: &'a str) -> Row<'a> {
        let mut f = s.split('\t');
        let (a, b, c) = (f.next().unwrap_or(""), f.next(), f.next());
        match b {
            // Three fields: the first is the kind.
            Some(label) => Row {
                kind: HlKind::from_name(a).unwrap_or(HlKind::Default),
                label,
                detail: c.unwrap_or(""),
            },
            // One field: all label, no claim about what it is.
            None => Row { kind: HlKind::Default, label: a, detail: "" },
        }
    }

    /// The letter in the badge. Deliberately a letter and not an icon glyph: an
    /// icon font is not something this editor ships or can assume, and a
    /// missing glyph draws as a box, which is worse than dull.
    fn badge(&self) -> &'static str {
        match self.kind {
            HlKind::Function => "ƒ",
            HlKind::Type => "T",
            HlKind::Keyword => "k",
            HlKind::Constant => "c",
            HlKind::Variable => "v",
            HlKind::String => "\"",
            HlKind::Number => "#",
            HlKind::Comment => "-",
            _ => "·",
        }
    }
}

/// Cells between one which-key column and the next.
const WHICH_KEY_GUTTER: usize = 2;

/// Rows a which-key panel wants for `n` entries of at most `widest` cells, in a
/// panel `cols` cells across and with room for `max_rows`.
///
/// As *few* rows as the width allows, filled column-major when drawn. Entries
/// are short — `f +file` — so a which-key that is taller than it is wide has
/// stopped being a hint and become a menu, which is the thing the status line
/// was already failing to be.
fn which_key_rows(widest: usize, n: usize, cols: usize, max_rows: usize) -> usize {
    let columns = (cols / (widest + WHICH_KEY_GUTTER).max(1)).max(1);
    n.div_ceil(columns).clamp(1, max_rows.max(1))
}

/// What of the dashboard fits in `fit` rows: the rows to draw, and how many
/// rows the logo keeps (`0` when it was dropped).
///
/// Least important first: the logo, then every blank gap (a blank banner line
/// is one), then the banner,
/// then the footer — so the menu, which is the part you act on, is the last
/// thing a short window loses. Since `line_spacing` made rows taller a 760px
/// window was already losing the bottom of START and the footer. When even the
/// menu does not fit, it is windowed to keep the selection on screen, because
/// a dashboard whose highlighted row is below the edge picks a file you cannot
/// see.
fn dashboard_fit(mut rows: Vec<Dash>, logo_rows: usize, fit: usize) -> (Vec<Dash>, usize) {
    // The logo's rows plus the blank one under it.
    if rows.len() + logo_rows + usize::from(logo_rows > 0) <= fit {
        return (rows, logo_rows);
    }
    let shed: [fn(&Dash) -> bool; 3] = [
        // A banner's own empty lines are gaps too: a config spaces its
        // epigraph out with them, and they should go before its words do.
        |r| matches!(r, Dash::Blank) || matches!(r, Dash::Banner(s) if s.trim().is_empty()),
        |r| matches!(r, Dash::Banner(_)),
        |r| matches!(r, Dash::Footer(_)),
    ];
    for drop in shed {
        if rows.len() <= fit {
            break;
        }
        rows.retain(|r| !drop(r));
    }
    if rows.len() > fit {
        let sel = rows
            .iter()
            .position(|r| matches!(r, Dash::Item { selected: true, .. }))
            .unwrap_or(0);
        let first = sel.saturating_sub(fit.saturating_sub(1));
        rows = rows.into_iter().skip(first).take(fit).collect();
    }
    (rows, 0)
}

/// `s` cut to `cols` characters, ellipsised when anything was lost.
///
/// Counts *characters*: candidates are file paths and Lisp symbol names, so a
/// byte-wise cut would both mis-measure a non-ASCII row and panic on a split
/// codepoint.
fn truncate(s: &str, cols: usize) -> String {
    if str_cells(s) <= cols {
        return s.to_string();
    }
    match cols {
        0 => String::new(),
        1 => "…".to_string(),
        // ponytail: truncates the tail, so two long paths sharing a prefix look
        // identical. Ceiling: deep directory trees. Upgrade path: elide the
        // middle, keeping the basename.
        //
        // Cells, not characters: a wide character that would only half fit is
        // dropped rather than cut, since half a glyph is what pushes everything
        // after it one column right.
        n => {
            let mut out = String::new();
            let mut used = 0;
            for c in s.chars() {
                let w = char_cells(c);
                if used + w > n - 1 {
                    break;
                }
                used += w;
                out.push(c);
            }
            out.push('…');
            out
        }
    }
}

/// A prompt label as a box title: `"Find file: "` -> `"Find file"`.
fn title_of(label: &str) -> &str {
    label.trim().trim_end_matches(':').trim_end()
}

/// Column at which to start drawing `s` so it lands centered in `cols` columns.
/// Counts *cells* — the dashboard banner is box-drawing art, so a byte count
/// would push it a third of the way off screen and a character count would
/// mis-centre any row with an emoji in it.
fn center_col(s: &str, cols: usize) -> usize {
    cols.saturating_sub(str_cells(s)) / 2
}

/// Cells between the key and the label it names.
const KEY_PAD: usize = 3;
/// Least gap between the longest label and the hint column. Four rather than
/// one or two: with a single space the hint reads as part of the label, and the
/// whole point of setting it flush right is that it is a different kind of
/// thing.
const HINT_PAD: usize = 4;

/// How wide the dashboard's menu block is, in cells: `(key column, everything
/// left of the hints, hint column)`. Every item shares them, which is what makes
/// the block a block — one left edge for the keys, one for the labels, one right
/// edge for the hints.
///
/// Headings are measured from the block's left edge rather than from the label
/// column, because that is where they are drawn. A section title longer than
/// every row under it would otherwise hang out of the block it is titling.
fn menu_widths(rows: &[Dash]) -> (usize, usize, usize) {
    let key_w = 1 + KEY_PAD;
    let (mut body, mut hint) = (0, 0);
    for row in rows {
        match row {
            Dash::Item { label, hint: h, .. } => {
                body = body.max(key_w + str_cells(label));
                if !h.is_empty() {
                    hint = hint.max(str_cells(h) + HINT_PAD);
                }
            }
            Dash::Heading(h) => body = body.max(str_cells(h)),
            _ => {}
        }
    }
    (key_w, body, hint)
}


// --- line overflow ---------------------------------------------------------
//
// Everything below counts *display cells*, never source chars and never bytes:
// a tab is several cells and a `→` is one, so wrapping on anything else puts
// the break in the wrong place (or, for bytes, mid-codepoint).

/// The cell range `[start, end)` shown on each display row of a line, in order.
/// Truncation takes the first of these and nothing else.
///
/// Where the rows *are* is [`wrap_breaks`]'s answer and not this function's —
/// core's `j` and `k` read the same list, and a renderer that broke lines
/// somewhere else would draw the cursor where core does not think it is.
///
/// ponytail: a wide character whose first cell is the last column of a row is
/// still cut in half, because a break opportunity is a space and `漢漢漢` has
/// none. Ceiling: a CJK paragraph in a narrow pane. Upgrade path is the UAX #14
/// note on `wrap_breaks`, which subsumes this.
fn wrap_rows(breaks: &[usize], len: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
    (0..breaks.len()).map(move |r| wrap_row_range(breaks, r, len))
}

/// Column of the truncation marker for a line of `len` cells in `cols`
/// columns, or `None` when the whole line is visible.
///
/// A line that exactly fills the pane is *not* marked: the marker claims there
/// is more text, and it costs a column to say so, so saying it falsely is worse
/// than staying quiet.
fn truncation_marker(len: usize, cols: usize) -> Option<usize> {
    (cols > 0 && len > cols).then(|| cols - 1)
}

/// The part of display-cell range `sel` that lands on row `[rs, re)`, as
/// columns within that row — `None` when it misses the row entirely.
///
/// Clipped to the row's own end and not to `cols`, which is what stops a
/// selection running off the pane *and*, since the rows stopped being uniform,
/// what stops it running past a short row into the whitespace beside it: the
/// range may extend one cell past the line's last character (the newline a
/// linewise selection swallows) and a row's range is unbounded to the right
/// until it is cut here.
fn row_span(sel: (usize, usize), rs: usize, re: usize) -> Option<(usize, usize)> {
    let (a, b) = (sel.0.max(rs), sel.1.min(re));
    (b > a).then(|| (a - rs, b - rs))
}

/// (row, column) of a cursor on display cell `vc` of a line whose rows start at
/// `breaks`, in a pane `cols` wide.
///
/// The cursor may sit one cell *past* the last character — insert mode at end
/// of line — and on a line ending exactly at the pane's edge that cell is the
/// first column of a row this line does not own. Emacs opens a continuation row
/// for it; we park it on the trailing margin of the last row the line does own,
/// one cell left of where Emacs draws it and, more importantly, inside the
/// pane. Truncated lines (one row) land there too: with no horizontal scrolling
/// there is nowhere else to say "the cursor is off to the right".
fn cursor_pos(vc: usize, breaks: &[usize], len: usize, cols: usize) -> (usize, usize) {
    if cols == 0 {
        return (0, 0);
    }
    // Past the line's last cell: the trailing margin of the last row, as above.
    // Asked before the row lookup because `wrap_row_of` would answer the last
    // row anyway and then subtract the wrong start.
    if vc > len {
        return (breaks.len().saturating_sub(1), cols);
    }
    let r = wrap_row_of(breaks, vc);
    let (start, _) = wrap_row_range(breaks, r, len);
    ((r).min(breaks.len().saturating_sub(1)), (vc - start).min(cols))
}

/// Buffer lines that fit in `rows` display rows, given each line's row count in
/// `heights` counting down from the first visible line — the window's
/// `viewport_lines`.
///
/// When the buffer ends with the pane not full, the slack is topped up from
/// `above` — the lines *before* the first visible one, nearest first. Core
/// clamps `scroll` against this number (`len_lines - viewport_lines` is the
/// furthest it will scroll), so a count that simply shrank at the end of the
/// file would let the view scroll past it.
///
/// Topping up **by line and not by row** is the whole of the correction here.
/// The slack used to be charged one line per leftover row, which is exact while
/// every line is one row tall and a lie the moment one is not: stepping back
/// four lines to fill four rows adds *more* than four rows when one of them
/// wraps, so the clamp dragged the view up past the end of the file and the last
/// line went off the bottom — and stayed off, since a full window reports no
/// slack to correct itself with. Counting the lines that actually fill those
/// rows makes `len_lines - viewport_lines` the exact scroll at which the last
/// line sits on the bottom row, which is what core has always believed it was.
///
/// A single line taller than the whole pane still reports 1, which is what keeps
/// scrolling able to step over it.
///
/// A height of **0** is a folded line, and is the reason this adds `h` rather
/// than `h.max(1)`: such a line spans a buffer line and occupies no row, so it
/// has to be counted as a line — or `scroll` could never step over a fold — and
/// must not be charged a row.
fn lines_in_rows(
    heights: impl IntoIterator<Item = usize>,
    above: impl IntoIterator<Item = usize>,
    rows: usize,
) -> usize {
    let (mut used, mut lines) = (0usize, 0usize);
    for h in heights.into_iter().chain(above) {
        if used >= rows {
            break;
        }
        used += h;
        lines += 1;
    }
    lines
}

/// [`lines_in_rows`] for a real buffer. Only the visible lines are expanded —
/// the iterator is lazy and the count stops as soon as the pane is full — so a
/// 10k-line file costs one screenful, same as drawing it.
fn visible_lines(
    m: Metrics,
    buf: &Buffer,
    scroll: usize,
    rows: usize,
    text_w: i32,
    set: &Settings,
) -> usize {
    let wrap = zemacs_core::wraps(buf, set);
    // Truncation with nothing folded and nothing typeset is one row per line,
    // and the general path below would agree with it more slowly. A fold, a
    // scale, a prefix and an image each break that identity — the first by
    // removing rows, the second and fourth by claiming extra ones, the third by
    // narrowing the line into an earlier wrap — which is why this is not simply
    // the overflow mode.
    if !wrap && !buf.overlays().iter().any(reshapes_lines) {
        return rows;
    }
    let rows_of = |l| line_rows(m, buf, l, text_w, wrap, set.tab_width);
    // The second range is walked only when the file ends before the pane is
    // full, and then only far enough to fill it — see [`lines_in_rows`], which is
    // where the reason it counts lines rather than rows is written down.
    lines_in_rows(
        (scroll..buf.len_lines()).map(rows_of),
        (0..scroll).rev().map(rows_of),
        rows,
    )
}

/// Whether an overlay can make a line occupy a different number of rows than its
/// text alone would. The one predicate [`visible_lines`] skips its whole slow
/// path on, so anything added to [`LineBox`] belongs here too — and so does
/// `image`, which is not in [`LineBox`] at all but claims rows just the same
/// (see [`image_tall`]). Leaving it out is what let a truncating pane holding a
/// display equation take the fast path and report the pane's full height.
fn reshapes_lines(o: &Overlay) -> bool {
    o.fold || o.scale.is_some() || o.line_prefix.is_some() || o.image.is_some()
}

/// Display rows buffer line `l` occupies: none at all when a fold is hiding it,
/// one when the pane truncates body-size text, and its wrapped height times its
/// type size otherwise — never fewer than an image on it claimed.
///
/// The counting twin of the drawing loop, and the reason folding is a *line*
/// mechanism rather than another overlay payload: everything else an overlay
/// carries replaces cells with cells, and this is a height of zero. A scale is
/// the same mechanism pointing the other way — a height of two or three — which
/// is why both are resolved here and not in two places.
///
/// The final `max` is [`Renderer::draw_document`]'s `need`, spelled the same
/// way, and it is the whole of what used to make a pane report more lines than
/// it drew: the draw loop grew a line to hold its equation and this did not.
fn line_rows(
    m: Metrics,
    buf: &Buffer,
    l: usize,
    text_w: i32,
    wrap: bool,
    tab_width: usize,
) -> usize {
    let start = buf.line_start(l);
    if fold_hiding(buf.overlays(), start).is_some() {
        return 0;
    }
    let b = line_box(
        &line_style(buf.overlays(), start, start + buf.line_len(l)),
        text_w,
        m.cell_w,
    );
    let visual = match wrap {
        true => wrap_breaks(&line_cells(buf, l, tab_width), b.cols).len(),
        false => 1,
    };
    (visual * b.tall).max(image_tall(m, buf, l))
}

/// Visual rows of a line the draw loop actually walks, given the `fits` display
/// rows it was granted, the `tall` display rows one visual row of it costs, and
/// the `text_rows` its own text occupies.
///
/// Two clamps, and the second is the one worth a function. Rows that *begin*
/// inside the pane is the first: the last of them may overhang the bottom edge
/// and is clipped there, the same trade a tall image already makes.
///
/// The second is that a line never gets more visual rows than its text has, and
/// it is load-bearing rather than tidy. `fits` comes from a `max` with the rows
/// an *image* on the line claimed, so a tall fragment on a **truncated** line
/// used to buy row 1 and row 2 of a line the pane had already decided to cut at
/// row 0. The loop then sliced `cells[rs .. rs + shown]` on those rows with a
/// `shown` the truncation marker had pinned at `cols - 1` — past the end of any
/// line only a little wider than the pane, and a panic rather than a smear.
///
/// It is also the only reading under which the three row counts agree:
/// [`line_rows`] and [`offset_at`] both spend one visual row on a truncated line
/// whatever is drawn on it, so a click and a scroll clamp already believed this.
fn drawn_rows(fits: usize, tall: usize, text_rows: usize) -> usize {
    fits.div_ceil(tall.max(1)).min(text_rows.max(1))
}

/// The cells of buffer line `l`. The renderer's one entry into
/// [`zemacs_core::display`], and the same call `Editor::line_cells` makes — `j`
/// and the glyph it lands on have to be laid out by the same function.
///
/// Overlays included, which is what a click and a row count both need: a heading
/// whose stars became one bullet is shorter than its text, so the character
/// under the pointer and the row a wrapped line ends on are both decided after
/// the substitution. The draw loop does not come through here only because it
/// also has images, which need a cell width in pixels.
fn line_cells(buf: &Buffer, l: usize, tab_width: usize) -> Vec<(char, usize)> {
    let start = buf.line_start(l);
    let end = start + buf.line_len(l);
    let text = buf.slice_string(start, end);
    zemacs_core::display::line_cells(&text, tab_width, buf.overlays(), start, end)
}


/// What the gutter says beside buffer line `line`.
///
/// Absolute is the buffer line number; relative is the distance in **buffer
/// lines** from the cursor's, and the cursor's own line keeps its absolute
/// number — vim's `number relativenumber` pair, and Emacs'
/// `display-line-numbers-current-absolute`.
///
/// It used to count *visual rows*, on the argument that `j` and `k` move by row
/// here, so `3j` should land on the row labelled 3. That argument is correct and
/// the result was still wrong, because it made the gutter unreadable at exactly
/// the moment it had the most to say: a wrapped line got a number on every one
/// of its rows, so one line of prose showed three descending numbers and looked
/// like three lines. Worse, a wrapped line *containing the cursor* showed its
/// absolute number on one row and a relative number on the others — the same
/// line labelled two different things.
///
/// One number per line, then, and the continuation rows stay blank in both
/// modes. What it costs is real and small: with wrapping on, `3j` may land
/// somewhere other than the line labelled 3, because the count is of lines and
/// the motion is of rows. Wrapping is off in every code buffer, and counted
/// jumps are not how anyone reads prose.
///
/// ponytail: Emacs makes this a choice — `display-line-numbers-type` is `t`,
/// `'relative` or `'visual`, and the old behaviour was `'visual`. If someone
/// wants it back, that is the setting to add, not a second numbering rule.
fn gutter_number(line: usize, cur_line: usize, relative: bool) -> usize {
    match relative && line != cur_line {
        true => line.abs_diff(cur_line),
        false => line + 1,
    }
}

/// Digits reserved for the line-number gutter. Sized from the whole file so the
/// text column does not shift as you scroll into four-digit territory.
fn gutter_digits(buf: &Buffer) -> usize {
    buf.len_lines().to_string().len().max(3)
}

/// Whether `buf` shows a line-number gutter at all.
///
/// The buffer decides, falling back to the editor. Per buffer because the
/// gutter is drawn per *pane*: an org file and a source file side by side want
/// different answers, and a single editor-wide flag can only give them the same
/// one — whichever mode was entered last.
///
/// The two kinds are not a policy anyone configures. A dashboard is a menu and a
/// terminal's rows are a grid the shell owns; neither has buffer lines to
/// number, so neither is a decision Lisp should have to remember to make.
///
/// **Its own function because two loops ask it**, and they used to ask it
/// differently: [`gutter_w`] reserved the columns from *this* answer while the
/// draw loop decided whether to write a number from `settings.line_numbers`
/// alone. On the config we ship — `(set-line-numbers t)` plus
/// `(set-no-gutter-modes '("org-mode" …))` — those two disagree on every org
/// buffer, which reserved no columns and then printed the numbers into the first
/// three of the text.
/// `pub` for a third caller that does not draw: `--control`'s `screen` renders
/// the panes as text and has to agree with the two loops here about whether
/// there is a number column, or it reports a gutter the editor is not showing.
/// Exported rather than restated for the reason the paragraph above gives — the
/// last time this rule existed in two places they disagreed on every org buffer.
pub fn gutter_on(buf: &Buffer, set: &Settings) -> bool {
    match buf.kind {
        BufferKind::Dashboard | BufferKind::Terminal => false,
        _ => buf.line_numbers.unwrap_or(set.line_numbers),
    }
}

/// Width of the line-number gutter in pixels — zero when they are off. Both the
/// row count and the drawing loop need it, and they must not disagree about how
/// many columns the text has left.
fn gutter_w(buf: &Buffer, set: &Settings, cell_w: i32) -> i32 {
    match gutter_on(buf, set) {
        true => (gutter_digits(buf) as i32 + 1) * cell_w,
        false => 0,
    }
}

// --- overlays --------------------------------------------------------------

/// One overlay's claim on a line, in line-relative source char offsets.
type OverlayRun<'a> = (usize, usize, &'a Overlay);

/// The overlays touching `[start, end)`, clipped to it and rebased to
/// line-relative char offsets, in creation order.
///
/// A linear scan of the whole list per line. ponytail: the same ceiling
/// `zemacs_core::overlay` names — right for the tens of overlays a config makes
/// by hand, wrong for one per hit of a search, and the fix is on that side.
fn overlays_for_line<'a>(overlays: &'a [Overlay], start: usize, end: usize) -> Vec<OverlayRun<'a>> {
    overlays
        .iter()
        .filter(|o| on_line(o, start, end))
        .map(|o| (o.start.max(start) - start, o.end.min(end) - start, o))
        .collect()
}

/// The foreground and background in force at line-relative source char `src`,
/// each as the colour to use — `None` where no overlay claimed one.
///
/// Later beats earlier, and *per attribute*: an overlay that sets only a
/// background leaves an earlier one's foreground alone, which is what makes a
/// highlight and a face stack rather than fight.
///
/// A literal colour outranks a face name on the same overlay, per
/// [`Overlay::fg_rgb`] — a terminal's grid is the one producer that has no face
/// to name. The `HlKind`s come back too, because the *font* is picked from the
/// face and only the ink comes from here.
fn overlay_face(
    runs: &[OverlayRun],
    src: usize,
    theme: &Theme,
    fallback: [f32; 3],
) -> (Option<HlKind>, Option<[f32; 3]>, Option<[f32; 3]>) {
    let (mut face, mut fg, mut bg) = (None, None, None);
    for &(s, e, o) in runs {
        if s <= src && src < e {
            face = o.face.or(face);
            fg = o.fg_rgb.or_else(|| o.face.map(|k| theme.color(k, fallback))).or(fg);
            bg = o
                .bg_rgb
                .or_else(|| o.background.map(|k| theme.color(k, fallback)))
                .or(bg);
        }
    }
    (face, fg, bg)
}

/// Whether the text at line-relative source char `src` is set bold and italic,
/// with `base` — the style the theme gives the face in force there — underneath
/// the overlays.
///
/// [`overlay_face`]'s sibling, and separate from it on purpose: colour and
/// weight resolve by the same rule but are consumed at different moments — a
/// colour picks the `set_color_mod`, a weight picks the *face*, and only the
/// second can make the renderer open a font. Same tri-state, so `Some(false)`
/// from a later overlay takes an earlier one's bold off and `None` leaves it.
///
/// `base` is the bottom of that same stack rather than a separate thing OR'd on
/// at the end, and it has to be: the theme's face is the least specific claim
/// about this cell, so it is the one an overlay saying `normal` out loud gets to
/// overrule. `FaceStyle::default()` restores the old behaviour exactly, which is
/// what an unstyled face and an unfaced cell both pass.
fn overlay_emphasis(runs: &[OverlayRun], src: usize, base: FaceStyle) -> (bool, bool) {
    let (mut bold, mut italic) = (None, None);
    for &(s, e, o) in runs {
        if s <= src && src < e {
            bold = o.bold.or(bold);
            italic = o.italic.or(italic);
        }
    }
    (bold.unwrap_or(base.bold), italic.unwrap_or(base.italic))
}

/// The type sizes the renderer will ever open a face at, as percentages of the
/// body size. A `scale` from Lisp is snapped to the nearest of them.
///
/// **This list is the glyph cache's bound**, and that is why it is a list rather
/// than a range: a face is a `Font` plus a texture per character it has drawn,
/// so an editor that honoured `1.37×` literally would open a face and grow a
/// cache per distinct number any config ever passed. Four steps times four
/// styles is sixteen possible faces, and the two the editor draws almost
/// everything in are not even in this map (see [`Renderer::faces`]).
///
/// Snapping rather than clamping-and-rounding because the steps are not evenly
/// spaced: they are the sizes a document actually uses — body, a subheading, a
/// heading, a title — and a config asking for 1.4 wants the 1.5 rather than a
/// face of its own.
const SCALE_STEPS: [u16; 4] = [100, 125, 150, 200];

/// The step nearest `pct`. Out of range clamps to the ends, which is the honest
/// answer for `0.5×` (there is no smaller step: shrinking text is a separate
/// problem, since a cell narrower than the body's would make a *short* line and
/// nothing wants that) and for `4×` alike.
fn scale_step(pct: u16) -> u16 {
    *SCALE_STEPS
        .iter()
        .min_by_key(|s| s.abs_diff(pct))
        .expect("SCALE_STEPS is not empty")
}

/// A body-size measurement at `pct` of body size. One pixel minimum, since a
/// zero-wide cell is a division by zero two functions later.
fn scaled(v: i32, pct: u16) -> i32 {
    (v * pct as i32 / 100).max(1)
}

/// Everything the overlays touching a line say about the **line** rather than
/// about its cells: how big its type is, what colour the band behind it is, and
/// what sits in front of it.
///
/// Resolved once per line and then consulted by four different loops — the draw
/// pass, the row count, the cursor's row, and the click map — which is the only
/// way those four can agree about where a line ends.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct LineStyle<'a> {
    /// Percent of body size, already snapped to a [`SCALE_STEPS`] entry. 0 means
    /// nothing claimed a size, and reads as 100 everywhere below.
    scale: u16,
    background: Option<HlKind>,
    /// The prefix and the colour to draw it in — one overlay carries both, so a
    /// quote bar is `(overlay-put ov 'line-prefix "▎ ")` beside that overlay's
    /// own `face` rather than a second colour property nothing else would use.
    prefix: Option<(&'a str, Option<HlKind>)>,
    /// A mark for the gutter, and its colour, the same way. Deliberately *not*
    /// folded into `prefix`: this one is not part of [`LineBox`] at all, because
    /// the whole point of it is that it takes no columns off the line — see
    /// [`zemacs_core::Overlay::gutter`].
    gutter: Option<(&'a str, Option<HlKind>)>,
}

/// The line attributes in force on `[start, end)`.
///
/// Later beats earlier per attribute, as everywhere else here — *except* the
/// scale, which is a `max`. An overlay cannot shrink a line under another
/// overlay's type: the row height has to hold every run on the line, and a
/// last-wins rule would let a later 1× overlay clip a 2× one's glyphs into the
/// line below.
fn line_style<'a>(overlays: &'a [Overlay], start: usize, end: usize) -> LineStyle<'a> {
    let mut style = LineStyle::default();
    for o in overlays.iter().filter(|o| on_line(o, start, end)) {
        if let Some(s) = o.scale {
            style.scale = style.scale.max(scale_step(s));
        }
        style.background = o.line_background.or(style.background);
        if let Some(p) = &o.line_prefix {
            style.prefix = Some((p.as_str(), o.face));
        }
        if let Some(g) = &o.gutter {
            style.gutter = Some((g.as_str(), o.face));
        }
    }
    style
}

/// One buffer line's grid, once its overlays have had their say.
///
/// The four numbers every loop that touches a line needs, and the reason they
/// travel together: a scaled line has a wider cell *and* a taller row *and*
/// therefore fewer columns, and a prefix takes columns off the front. Working
/// any one of them out without the others is how the cursor ends up drawn in a
/// column the text is not in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LineBox {
    /// Cell width for this line, in pixels.
    cw: i32,
    /// Display rows one *visual* row of this line occupies. This is the whole of
    /// "a scaled line is taller": [`image_rows`] already established that a line
    /// may own several rows, and a scaled one claims them by the same rule, so
    /// `doc_lines`, `scroll` and the gutter keep counting whole rows.
    tall: usize,
    /// Pixels this line's text is pushed right by its prefix.
    indent: i32,
    /// Columns of text left after the prefix.
    cols: usize,
}

/// [`LineBox`] for a line styled `style`, given `text_w` pixels between the
/// gutter and the pane's right edge.
///
/// `tall` is `ceil(scale)` and nothing cleverer: a run set at 1.5× has a 1.5×
/// em box, so it needs two of the body's rows and gets exactly two. The type
/// sits at the *bottom* of that block — see the draw loop — which puts the slack
/// above the line, where a heading wants its air.
fn line_box(style: &LineStyle, text_w: i32, cell_w: i32) -> LineBox {
    let pct = style.scale.max(100);
    let cw = scaled(cell_w, pct);
    let indent = match style.prefix {
        Some((p, _)) => str_cells(p) as i32 * cw,
        None => 0,
    };
    LineBox {
        cw,
        tall: usize::from(pct).div_ceil(100),
        indent,
        cols: visible_cols(text_w - indent, cw),
    }
}

/// Cells a bitmap `width` pixels across reserves. At least one, so an image
/// narrower than a cell still hides the character it replaced.
fn image_cells(width: u32, cell_w: i32) -> usize {
    (width as usize).div_ceil(cell_w.max(1) as usize).max(1)
}

/// Display rows a bitmap needs, under the rule that its baseline lands on the
/// baseline of the *last* of them.
///
/// The vertical twin of [`image_cells`], and the only reason a row's height is
/// not a constant. One row already offers `ascent` pixels above the baseline —
/// which is every inline fragment, since `$x_1$` is set at the text's own size —
/// and anything taller than that buys whole further rows above it. `depth` is
/// the part that hangs *below* the baseline and is therefore free: it lands in
/// the last row's descender space, exactly where a `g` puts its tail.
fn image_rows(height: u32, depth: u32, line_h: i32, ascent: i32) -> usize {
    let above = (height as i32 - depth as i32).max(0) - ascent;
    1 + (above.max(0) as usize).div_ceil(line_h.max(1) as usize)
}

/// Display rows buffer line `l` must own because of the bitmaps on it — one
/// when there are none, which is every line of every file nobody has typeset.
///
/// **The one answer, asked by all four loops that spend rows.** It was written
/// out inside [`Renderer::draw_document`] and nowhere else, so the draw pass
/// grew a line to hold a display equation while [`line_rows`], [`visible_lines`]
/// and [`offset_at`] still charged it the rows its text alone needed. What that
/// cost: a click below an equation landed a row or two high, and the pane
/// reported a `viewport_lines` bigger than what it drew — which is the number
/// core clamps `scroll` against, so the view could run past the end of the file.
///
/// The two rules are the draw loop's own and are copied rather than re-derived.
/// An overlay *starting* on an earlier line contributes nothing here: its bitmap
/// belongs to that line, and this one is one of the blank rows it already bought.
/// And a fragment spanning several source lines is charged only the shortfall,
/// because those later lines are blank rows it owns — which is why
/// `\begin{equation}` is unchanged and a one-line `$$…$$` is not.
///
/// ponytail: a linear scan of the buffer's overlays per line, on top of the
/// three [`line_rows`] already makes (`fold_hiding`, `line_style`,
/// `line_cells`). Measured in `docs/boundary.org`: ≈7×10⁻⁵ ms per overlay per
/// frame per scan, so a fourth is 0.03 ms a frame at the two dozen overlays a
/// config makes by hand and 0.2 ms at the few thousand org-modern makes for a
/// long file. The `has_images` guard is what keeps that off every session that
/// has never rasterised anything, which is nearly all of them; the real upgrade
/// path is the one that crate names — an overlay list sorted by `start`, so a
/// line is binary-searched instead of scanned.
fn image_tall(m: Metrics, buf: &Buffer, l: usize) -> usize {
    if !m.editor.has_images() {
        return 1;
    }
    let start = buf.line_start(l);
    let end = start + buf.line_len(l);
    let mut tall = 1usize;
    for o in buf.overlays().iter().filter(|o| on_line(o, start, end)) {
        // A continuation row: the bitmap is the earlier line's, and this row is
        // one of the blank ones the substitution left behind.
        if o.start < start {
            continue;
        }
        let Some(img) = o.image.and_then(|i| m.editor.image(i)) else {
            continue; // no bitmap yet — the `display` string has the say, and it
                      // is text, so `line_cells` has already counted it
        };
        // The continuation rows the source lines became — but only the ones
        // still *drawn*. A preview of a `\begin{align}` folds its own rows
        // away, and a hidden row buys no height: counting it here is what let
        // the equation's lower half paint over the heading beneath it.
        let last = buf.text.char_to_line(o.end.saturating_sub(1));
        let blanked = (l + 1..=last)
            .filter(|&k| fold_hiding(buf.overlays(), buf.line_start(k)).is_none())
            .count();
        let want = image_rows(img.height, img.depth, m.line_h, m.ascent);
        tall = tall.max(want.saturating_sub(blanked).max(1));
    }
    tall
}

/// Highlight runs covering `[start, end)`, clipped to it and rebased to
/// line-relative char offsets.
///
/// `from` is a monotonic cursor into the (sorted) span list — pass the returned
/// value to the next line so the whole frame walks `highlights` once. It only
/// advances past spans that end before this line, so a span straddling a line
/// boundary is still seen by the next call.
fn spans_for_line(
    spans: &[Span],
    from: usize,
    start: usize,
    end: usize,
) -> (usize, Vec<(usize, usize, HlKind)>) {
    let mut next = from;
    while next < spans.len() && spans[next].end <= start {
        next += 1;
    }
    let mut out = Vec::new();
    let mut j = next;
    while j < spans.len() && spans[j].start < end {
        let (s, e) = (spans[j].start.max(start), spans[j].end.min(end));
        if s < e {
            out.push((s - start, e - start, spans[j].kind));
        }
        j += 1;
    }
    (next, out)
}

// --- scenes ----------------------------------------------------------------
//
// A scene is the other thing a window can show: a tree laid out in pixels by
// `crates/gui` rather than a grid of cells counted here. See `docs/gui.org`.
//
// **A scene adds no second font stack.** Everything below measures and paints
// through the `Face` cache the overlays already opened — same `SCALE_STEPS`,
// same `MAX_FACES`, same `MAX_FACE_GLYPHS`, same digest. The only thing that is
// new is that a scene asks the *font* how wide a string is instead of
// multiplying a cell width, which is the whole point of it: the grid's answer is
// arithmetic and a scene's has to be the truth, because there is no column for a
// wrong answer to be corrected against.
//
// A scene does add a second font *file*. Prose in the coding font is a grid of
// cells wearing a different hat, and a page is the one thing here that is not a
// grid — so `Family` picks between the monospace face and one proportional one,
// and that is the whole of the difference. It is a second file and not a second
// stack: one more bit in `FaceKey`, one more doubling of a closed `MAX_FACES`,
// the same `cached_face` door, the same failure-is-cached rule. Nothing a
// document can write opens a third.

/// Everything that would move a box if it changed, in one number.
///
/// The scene itself — every node, every run, every byte of text, and the scroll
/// offset, since layout is what applies it — plus the viewport it is being laid
/// out in and the point size the body is open at, because a resize and a
/// font-size change both relayout a document that did not itself change.
///
/// A hash rather than a comparison against a kept copy, for the space: a
/// curriculum's arena is the document, and holding two of them to notice that
/// one equals the other costs more than measuring it again would have.
fn scene_key(scene: &Scene, viewport: zemacs_core::Rect, point_size: u16) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    scene.hash(&mut h);
    (viewport.x, viewport.y, viewport.w, viewport.h, point_size).hash(&mut h);
    h.finish()
}

/// The [`Cut`] a scene [`Style`] asks for.
///
/// The snap is [`scale_step`], exactly as an overlay's `scale` is snapped, and
/// it is what keeps the face cache's key space closed: a scene is written by
/// hand in Lisp and would otherwise open a face per distinct percentage anybody
/// ever typed. `size: 0` is a legal `u16` and no type size at all, and snaps to
/// the body — [`scale_step`] answers the nearest step, and nothing is nearer to
/// nothing than 100.
fn scene_cut(style: Style) -> Cut {
    Cut {
        pct: scale_step(style.size),
        bold: style.bold,
        italic: style.italic,
        // Straight through, and the only field that needs no snapping: there
        // are two families and a document cannot name a third.
        family: style.family,
    }
}

/// Advance of `text` in `font`, or the grid's own arithmetic when there is no
/// face to ask.
///
/// `None` is a face [`open_face`] refused — a font file that will not open at
/// that point size — and the fallback is deliberately the *body* metric scaled,
/// not zero: a paragraph measured at zero wraps every word onto one line and
/// stacks the whole document in one place, which is a great deal harder to
/// recognise as a missing font than text that is merely spaced like the grid.
///
/// One face for the whole string, which is why [`Measure::advance`] hands it one
/// character at a time: the face is a per-character answer once a symbol the
/// prose font lacks can be substituted into the mono one. That costs nothing —
/// the sum below is already per character — and it keeps the rule below the one
/// rule rather than two.
fn advance_in(font: Option<&Font>, cell_w: i32, text: &str, pct: u16) -> i32 {
    match font {
        // Summed per character, *not* `size_of` of the whole string, and the
        // difference is not pedantry. `draw_text_frame` blits one glyph at a
        // time and steps the pen by this same function asked one character at a
        // time, so the only measure that can agree with what lands on screen is
        // the one added up the same way. `size_of` of a whole string is narrower
        // than its own characters summed whenever a face has side bearings the
        // shaper would tuck together — a sheared italic most of all — and the
        // symptom is not a loose line but a *broken* one: the run measures short,
        // the next piece is placed at that short width, and an italic quote
        // renders its neighbour as `sidesrather`.
        //
        // A proportional face makes this class of bug the *norm* rather than the
        // exception — kerning pairs and side bearings are what a text face is
        // for — so the rule hardens into an invariant here: **this function is
        // defined as the sum of its characters' advances, and the draw loop is
        // defined as stepping by this function per character.** Neither can be
        // rewritten in terms of a whole string without rewriting the other in
        // the same edit, and `a_prose_face_measures_a_string_as_exactly_the_sum
        // _of_its_characters` is the assertion of it against a real font.
        Some(f) => {
            let mut buf = [0u8; 4];
            text.chars()
                .map(|c| f.size_of(c.encode_utf8(&mut buf)).map_or(0, |(w, _)| w as i32))
                .sum()
        }
        // Cells rather than characters, so a wide character still measures two
        // of them — the same rule `draw_weighted` follows on the grid.
        None => str_cells(text) as i32 * scaled(cell_w, pct),
    }
}

/// Line height and ascent for `font`, or the body's own scaled, on the same
/// terms as [`advance_in`].
///
/// The ascent is the number that puts a 200% word, an inline equation and the
/// body text around them on one baseline, and it is also where a glyph texture
/// is blitted *from*: SDL_ttf renders a string with its baseline this far down,
/// so `baseline - ascent` is the top-left the blit wants. Getting it from the
/// same call layout got its metrics from is what stops the two disagreeing.
fn line_in(font: Option<&Font>, line_h: i32, ascent: i32, pct: u16) -> (i32, i32) {
    match font {
        Some(f) => (f.recommended_line_spacing().max(1), f.ascent().max(0)),
        None => (scaled(line_h, pct), scaled(ascent, pct)),
    }
}

/// The two questions `crates/gui` asks a font, answered by the faces this
/// renderer already has open.
///
/// # The `&self` in `advance`
///
/// `Measure` takes `&self` and the face cache is a `&mut` structure, and the two
/// are reconciled by a **pre-pass**: [`Renderer::layout_scene`] opens every face
/// the scene's runs name *before* handing itself to the layout engine, so
/// measuring is a pure read of a map that is already populated. The alternatives
/// were a `RefCell` around `faces` — which would put a runtime borrow on
/// [`Renderer::draw_glyph_in`], the hottest path there is, to serve a call that
/// happens once per relayout — and a separate struct borrowing the fonts, which
/// would have to be `pub` and would therefore put `sdl3::ttf::Font` in this
/// crate's public API. The pre-pass costs one walk of the arena and changes
/// nothing about how a glyph is drawn.
///
/// And it degrades rather than fails: a style whose face is not in the map is
/// measured on the body metric rather than at zero, so a caller who skipped the
/// pre-pass gets a document spaced like the grid instead of a document collapsed
/// into a single point.
impl Measure for Renderer {
    /// Summed one character at a time **through the same substitution the
    /// painter uses**, because the face is a per-character answer: a `□` in a
    /// paragraph of Charter is set in the coding face, and measuring the run as
    /// one string in one face would reserve Charter's `.notdef` for it and then
    /// blit the coding face's box into that space. [`advance_in`] is still the definition of "the
    /// sum of a string's characters in one face" and is still what does the
    /// arithmetic; this loop is what decides which face each character's turn
    /// belongs to, and [`Renderer::glyph_face`] is where that is decided.
    fn advance(&self, text: &str, style: Style) -> i32 {
        let cut = scene_cut(style);
        let key = self.cut_key(cut);
        // Found once for the run rather than per character: a substitution is a
        // handful of symbols in a page of prose, and everything else wants this
        // same font.
        let named = self.face_font(key);
        let mut buf = [0u8; 4];
        let mut w = 0;
        for c in text.chars() {
            let face = self.glyph_face(key, c);
            let font = if face == key { named } else { self.face_font(face) };
            w += advance_in(font, self.cell_w, c.encode_utf8(&mut buf), cut.pct);
        }
        w
    }

    /// The run's own face and no substitution, deliberately: the line box is a
    /// property of the paragraph, and letting one borrowed glyph vote on it would
    /// let a single checkbox change the leading of the text around it.
    fn line(&self, style: Style) -> (i32, i32) {
        let cut = scene_cut(style);
        let font = self.face_font(self.cut_key(cut));
        line_in(font, self.line_h, self.ascent, cut.pct)
    }
}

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
    fn cut_key(&self, cut: Cut) -> FaceKey {
        on_this_box(face_key(self.point_size, cut), self.prose_path.as_deref())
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
    fn body_face(&self, key: FaceKey) -> Option<bool> {
        match key.style {
            0 if key.point_size == self.point_size => Some(false),
            1 if key.point_size == self.point_size => Some(true),
            _ => None,
        }
    }

    /// The font handle behind `key`, without opening anything.
    fn face_font(&self, key: FaceKey) -> Option<&Font<'static>> {
        match self.body_face(key) {
            Some(false) => Some(&self.body.font),
            Some(true) => Some(&self.bold.font),
            None => self.faces.get(&key)?.as_ref().map(|f| &f.font),
        }
    }

    /// The face `c` is really set in, when the run it came from named `key`.
    ///
    /// The `&self` half of [`substituted`], which is where the decision lives and
    /// why there may only be one of it. This is the *only* caller of that, and
    /// everything that needs to know which face a character belongs to — the
    /// measure, the paint, and the baseline the paint blits against — calls this.
    /// The font is passed as a closure so that the ASCII gate short-circuits
    /// before the lookup happens at all, which is most characters of most pages.
    fn glyph_face(&self, key: FaceKey, c: char) -> FaceKey {
        substituted(key, |k| self.face_font(k), c)
    }

    /// How far below the top of a glyph texture SDL_ttf puts the baseline for
    /// `key`'s face — which is the number that turns a baseline into the
    /// top-left corner a blit wants. Degrades on exactly [`line_in`]'s terms.
    fn face_ascent(&self, key: FaceKey, pct: u16) -> i32 {
        line_in(self.face_font(key), self.line_h, self.ascent, pct).1
    }

    /// Open every face `scene` will be measured in, so that [`Measure`] can
    /// answer from `&self`.
    ///
    /// Bounded by construction rather than by a cap of its own: [`scene_cut`]
    /// snaps to a [`SCALE_STEPS`] entry, so the keys a whole document can ask
    /// for are the same closed set of at most [`MAX_FACES`] that overlays could
    /// already ask for, and [`cached_face`] is the same door they go through.
    /// A scene therefore cannot widen the cache, only fill it.
    fn open_scene_faces(&mut self, scene: &Scene) {
        // Gathered first and opened after, because the gathering reads `self`
        // (for the body point size and for what is already open) and the
        // opening writes it. At most `MAX_FACES` entries, so the linear
        // `contains` is cheaper than a set.
        let mut want: Vec<FaceKey> = Vec::new();
        for id in 0..scene.len() {
            let Some(Node::Text { runs, .. }) = scene.node(id) else {
                continue;
            };
            for r in runs {
                let Run::Text { style, .. } = r else { continue };
                let key = self.cut_key(scene_cut(*style));
                // The named face *and* the one [`substituted`] can send a
                // character to, because a face that is not open measures on the
                // grid metric: a `□` substituted into a mono face nobody had
                // opened yet would be measured as a cell during layout and as a
                // real glyph a moment later, once the painter's own
                // `cached_face` had opened it — two different widths for one
                // character in one paragraph. Unconditional rather than only for
                // the runs that need it, since finding out would mean walking
                // every character of the document to save opening a face inside
                // the same closed `MAX_FACES` bound. `mono()` of a mono key is
                // itself, and the body cuts are fields rather than entries, so
                // for the common page this adds nothing at all.
                for k in [key, key.mono()] {
                    if self.face_font(k).is_none() && !want.contains(&k) {
                        want.push(k);
                    }
                }
            }
        }
        // Cloned once for the whole pre-pass, not per face: `cached_face` wants
        // the path while it holds `&mut self.faces`, and those are two fields of
        // one struct. Both families, because a document is prose with listings
        // in it and asking which of the two a page needs would be a walk of the
        // arena to save a `PathBuf`.
        let path = self.font_path.clone();
        let prose = self.prose_path.clone();
        for key in want {
            let file = face_file(key, &path, prose.as_deref());
            cached_face(&mut self.faces, file, key);
        }
    }

    /// The text rectangle a scene in frame `frame_index`'s current pane is
    /// drawn in, or `None` when that frame or pane is not there.
    ///
    /// The one place the viewport is decided, so that the paint, the wheel and
    /// the hit test cannot disagree about it. They would otherwise disagree by
    /// a padding and a modeline, which is a click landing in the paragraph
    /// above the one under the pointer.
    ///
    /// **No measure.** `doc_rect` takes `settings.text_width` for a document
    /// and zero here, for the reason the dashboard takes zero: a scene sets its
    /// own measure — that is what a `Block`'s `pad`, `width` and `align` are —
    /// and narrowing the pane underneath it would be the setting reaching past
    /// the document it is about, then the document centring itself inside the
    /// result.
    fn scene_viewport(&self, editor: &Editor, frame_index: usize) -> Option<zemacs_core::Rect> {
        let frame = editor.frames.get(frame_index)?;
        let pane = frame
            .panes(self.content_area())
            .into_iter()
            .find(|p| p.window == frame.current)?;
        let status_h = modeline_h(self.line_h, &editor.settings);
        Some(area_rect(doc_rect(area_of(pane.rect), status_h, 0)))
    }

    /// The focused pane's scene, laid out where it will be painted, with that
    /// viewport — `None` for a buffer drawn as a grid of cells, which is nearly
    /// all of them.
    ///
    /// For the app: the wheel needs the content height to clamp a scroll
    /// against, and a click needs the frames to hit test. Both focus the pane
    /// they are acting on first, which is what makes `editor.buffer` the buffer
    /// being scrolled or clicked; doing it any other way would leave the wheel
    /// moving one document's page while the keyboard was in another.
    pub fn scene_layout(
        &mut self,
        editor: &Editor,
        frame_index: usize,
    ) -> Option<(&Layout, zemacs_core::Rect)> {
        let scene = editor.buffer.scene.as_ref()?;
        let viewport = self.scene_viewport(editor, frame_index)?;
        let fresh = self.take_scene_layout(scene, viewport);
        Some((&self.scenes.insert(fresh).1, viewport))
    }

    /// The cached layout for `scene` in `viewport`, laid out again if what is
    /// in the cache was measured for something else — **taken out of the cache
    /// rather than borrowed from it**, because [`Renderer::draw_scene`] needs
    /// `&mut self` and a layout borrowed *from* self cannot be passed *to* it.
    /// Every caller puts it back.
    ///
    /// # How it decides the layout is stale
    ///
    /// By fingerprinting the scene's contents — see [`scene_key`] — rather than
    /// by a revision somebody has to remember to bump. Core says out loud that
    /// installing a scene deliberately does *not* move `Editor::revision`,
    /// because a scene is typeset rather than edited and the syntax spans that
    /// built its runs must survive; and a curriculum re-renders its whole page
    /// when one problem's state changes, so "same node count, same root, same
    /// buffer" is precisely the case that has to come out *different*. A
    /// content hash is the only test that cannot be fooled by that, and it is
    /// the same argument the frame digest makes one screen over: a fingerprint
    /// of what is actually there beats a list of fields to keep in step.
    ///
    /// The cost is one FNV walk of the arena per frame per scene pane, against
    /// a relayout that is a font call per word of the whole document — hashing
    /// a page is cheaper than measuring a paragraph of it.
    fn take_scene_layout(&mut self, scene: &Scene, viewport: zemacs_core::Rect) -> (u64, Layout) {
        let key = scene_key(scene, viewport, self.point_size);
        match self.scenes.take() {
            Some(hit) if hit.0 == key => hit,
            _ => (key, self.layout_scene(scene, viewport)),
        }
    }

    /// One pane's scene, laid out and painted where [`Renderer::draw_document`]
    /// would have painted its text.
    ///
    /// The colour resolver is where a `FaceId` stops being an integer: it is an
    /// index into the same `face-list` an `HlKind` names, so a scene follows a
    /// theme change for free and `crates/gui` still holds no dependency on
    /// core. `None` is the pane's own foreground — the only reading available,
    /// since there is no face that spells "default" — and it reaches here only
    /// from a run's style, because `draw_scene` never asks about a background
    /// or a fill the document left unset.
    fn draw_pane_scene(&mut self, editor: &Editor, scene: &Scene, doc: Area) {
        let viewport = area_rect(doc);
        let laid = self.take_scene_layout(scene, viewport);

        let fg = editor.settings.foreground;
        let theme = &editor.theme;
        // A number naming no face falls back to the pane's foreground rather
        // than to a face picked for it, on the same terms `HlKind::from_face_id`
        // answers `None`: the number arrived from arithmetic in Lisp. On a run
        // that is the right answer outright; on a block's background it paints
        // the foreground colour, which is wrong and *loudly* wrong, which is the
        // point — a colour quietly substituted is a bug you find by squinting.
        let colour = |face: Option<FaceId>| match face.and_then(HlKind::from_face_id) {
            Some(kind) => rgb(theme.color(kind, fg)),
            None => rgb(fg),
        };
        let image = |id: ImageId| editor.image(id);
        self.draw_scene(scene, &laid.1, viewport, &colour, &image);

        self.scenes = Some(laid);
    }

    /// Lay `scene` out inside `viewport`, measured in the real faces.
    ///
    /// The blessed entry point, because the pre-pass has to happen first and
    /// this is the only place that ordering is written down. Layout is not
    /// incremental — a scene relays out whole when it changes, never per frame —
    /// so this is reached through [`Renderer::take_scene_layout`], which is what
    /// decides whether it needs reaching at all.
    pub fn layout_scene(&mut self, scene: &Scene, viewport: zemacs_core::Rect) -> Layout {
        self.open_scene_faces(scene);
        let viewport = zemacs_gui::Rect {
            x: viewport.x,
            y: viewport.y,
            w: viewport.w,
            h: viewport.h,
        };
        zemacs_gui::layout(scene, viewport, &*self)
    }

    /// Paint a laid-out scene into `area`.
    ///
    /// `layout` is the answer [`Renderer::layout_scene`] gave for this scene,
    /// and `area` is the viewport it was given — a [`zemacs_gui::Frame`]'s rect
    /// is absolute in that viewport, with the scene's scroll already taken out,
    /// so painting it against a different one moves the whole document. A layout
    /// belonging to a *different scene* is not a panic either way: every id is
    /// looked up and a miss is skipped.
    ///
    /// `colour` resolves a [`FaceId`] — an index into the same `face-list` that
    /// names an `HlKind` — to a real colour, and `None` asks for the pane's own
    /// foreground, which is what a run with no face of its own is set in. It is
    /// a parameter rather than a `&Theme` so that everything below this line is
    /// paintable against `crates/gui` alone: the scene model deliberately holds
    /// an integer instead of a `HlKind`, and resolving it here would put the
    /// dependency back that the integer was chosen to avoid.
    ///
    /// `image` resolves an [`ImageId`] to its pixels, for the first sighting
    /// only — after that the texture cache answers. Same shape and same reason:
    /// the bitmap belongs to whoever produced it, and the renderer holds the
    /// upload rather than the source.
    ///
    /// Everything is clipped to `area`, and the clip in force on the way in is
    /// put back on the way out, so this can be called from inside a pane's own
    /// clip without stealing it.
    pub fn draw_scene<'i>(
        &mut self,
        scene: &Scene,
        layout: &Layout,
        area: zemacs_core::Rect,
        colour: &dyn Fn(Option<FaceId>) -> Color,
        image: &dyn Fn(ImageId) -> Option<&'i Image>,
    ) {
        let area = area_of(area);
        if area.w <= 0 || area.h <= 0 {
            return; // SDL dislikes an empty clip, and there is nowhere to draw
        }
        // Reading the clip is not a draw call and is deliberately not folded
        // into the digest: it changes no pixel, and the `set_clip` /
        // `clear_clip` that restore it are marked by those primitives.
        let restore = self.canvas.clip_rect();
        self.set_clip(area);

        // The scroll offset is already inside every rect below — the layout
        // engine applies it once, by starting the root above the viewport — so
        // a wheel notch normally moves the fills and the glyphs and the digest
        // moves with them. It is folded in anyway because "normally" is not
        // "always": the cull below drops every frame outside the pane, so a
        // scene scrolled past its own end draws *nothing*, and two different
        // offsets that both draw nothing would hash the same and the window
        // would never be put up again. The frame count comes along for the case
        // where the scene changed into one that happens to paint the same.
        self.mark([
            TAG_SCENE,
            u64::from(scene.scroll as u32),
            layout.frames.len() as u64,
            pack(area.w, area.h),
        ]);

        for f in &layout.frames {
            let r = f.rect;
            // Vertically outside the pane, which for a scrolled document is most
            // of it. Culled here rather than left to the clip because a
            // curriculum is thousands of frames and every one of them would
            // otherwise be a command SDL builds, queues and throws away. Two
            // scenes that are both entirely off-screen draw nothing and hash the
            // same, which is correct: they show the same picture.
            if r.h <= 0 || r.y + r.h <= area.y || r.y >= area.y + area.h {
                continue;
            }
            let Some(node) = scene.node(f.node) else {
                continue;
            };
            match node {
                Node::Block(b) => {
                    if let Some(face) = b.background {
                        self.fill(r.x, r.y, r.w, r.h, colour(Some(face)));
                    }
                    if let Some(face) = b.border {
                        self.stroke(r.x, r.y, r.w, r.h, colour(Some(face)));
                    }
                }
                Node::Rect { fill, .. } => {
                    if let Some(face) = fill {
                        self.fill(r.x, r.y, r.w, r.h, colour(Some(*face)));
                    }
                }
                // A figure. `depth` is inert at block level — there is no
                // baseline in a column of boxes to hang from — so the box is
                // exactly the rect layout gave it.
                Node::Image { image: id, .. } => {
                    if let Some(pixels) = image(*id) {
                        let (w, h) = (r.w.max(0) as u32, r.h.max(0) as u32);
                        self.blit_image(*id, pixels, r.x, r.y, w, h);
                    }
                }
                Node::Text { runs, .. } => self.draw_text_frame(runs, f, colour, image),
            }
        }

        match restore {
            sdl3::render::ClippingRect::Some(p) => self.set_clip(Area {
                x: p.x(),
                y: p.y(),
                w: p.width() as i32,
                h: p.height() as i32,
            }),
            // A clip admitting nothing, which is not the same as no clip. It
            // cannot arise from anything in this file — the pane loop skips a
            // pane dragged to nothing rather than clipping it away — so this
            // arm exists to keep the match total and honest.
            sdl3::render::ClippingRect::Zero => self.set_clip(Area {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            }),
            sdl3::render::ClippingRect::None => self.clear_clip(),
        }
    }

    /// One paragraph: every piece of every line, at the offset and on the
    /// baseline the layout engine recorded.
    fn draw_text_frame<'i>(
        &mut self,
        runs: &[Run],
        f: &SceneFrame,
        colour: &dyn Fn(Option<FaceId>) -> Color,
        image: &dyn Fn(ImageId) -> Option<&'i Image>,
    ) {
        for line in &f.lines {
            let baseline = f.rect.y + line.y + line.baseline;
            for p in &line.pieces {
                let left = f.rect.x + p.x;
                // A piece naming a run that is not there is arithmetic somebody
                // got wrong, and the same rule applies as to a dangling node id:
                // draw the rest of the document rather than take the frame down.
                let Some(run) = runs.get(p.run) else {
                    debug_assert!(false, "piece names run {} of {}", p.run, runs.len());
                    continue;
                };
                match run {
                    // On the baseline, hanging `depth` below it — which is the
                    // whole of why `depth` exists, and the difference between
                    // `$x_1$` sitting in the sentence and floating above it.
                    Run::Image {
                        image: id,
                        width,
                        height,
                        depth,
                        ..
                    } => {
                        let above = height.saturating_sub(*depth);
                        let top = baseline - i32::try_from(above).unwrap_or(i32::MAX);
                        if let Some(pixels) = image(*id) {
                            self.blit_image(*id, pixels, left, top, *width, *height);
                        }
                    }
                    Run::Text { text, style, .. } => {
                        // Byte offsets into UTF-8 that another crate computed.
                        // They *are* character boundaries — `wrap` finds its
                        // segments with `char_indices` and breaks a long word by
                        // `len_utf8` — and this is the assertion of that rather
                        // than the assumption: `get` answers `None` on a
                        // boundary that is not one, so a release build drops a
                        // piece where a `&text[..]` would panic mid-frame.
                        let Some(s) = text.get(p.start..p.end) else {
                            debug_assert!(
                                false,
                                "piece {}..{} is not on a character boundary of {text:?}",
                                p.start, p.end
                            );
                            continue;
                        };
                        let cut = scene_cut(*style);
                        let key = self.cut_key(cut);
                        // The blit is from the top-left of the glyph's own box,
                        // and the box's baseline is `ascent` down from there.
                        let ascent = self.face_ascent(key, cut.pct);
                        let c = colour(style.face);
                        let mut x = left;
                        for ch in s.chars() {
                            // ponytail: one `advance` per character, so the pen
                            // steps by exactly what the layout engine measured
                            // and a piece cannot end somewhere other than where
                            // its `width` said. That is a font call per visible
                            // character per frame — cheap against the blit next
                            // to it, and it assumes advances add, which the
                            // wrapper already assumes for the same fonts.
                            //
                            // The prose family is where that assumption stops
                            // being free: a text face has kerning pairs, and a
                            // pen stepped per glyph sets "AV" a pixel or two
                            // wider than a shaper would. Ceiling: prose that is
                            // very slightly loose in the pairs a designer
                            // tightened — never a piece that overruns its
                            // neighbour, because the *measure* is the same sum.
                            // Upgrade path is one shaped run per piece, which
                            // needs a shaper this editor does not have; the
                            // measure would have to move with it in the same
                            // edit or the sum and the shape disagree and the
                            // overlap comes back.
                            let mut buf = [0u8; 4];
                            let w = self.advance(ch.encode_utf8(&mut buf), *style);
                            // Resolved here rather than left to `draw_glyph`,
                            // because a substituted character is rasterised by a
                            // *different* face and SDL_ttf puts the baseline of a
                            // glyph texture that face's own ascent below its top.
                            // Blitting every glyph against the run's ascent would
                            // hang each `□` the difference between two faces'
                            // ascents below the line it belongs to — which reads
                            // as a checkbox that has fallen off the sentence, not
                            // as a font substitution. The measure above went
                            // through the same call, so the two cannot disagree
                            // about which face this is.
                            let face = self.glyph_face(key, ch);
                            let top = baseline
                                - if face == key {
                                    ascent
                                } else {
                                    self.face_ascent(face, cut.pct)
                                };
                            self.draw_glyph_in(ch, x, top, c, face, 0);
                            x += w;
                        }
                    }
                }
            }
        }
    }

    /// A hairline around `(x, y, w, h)`, as four fills — the outline three
    /// popups and a scene's `Block::border` all wanted, drawn once.
    ///
    /// Inside the rect rather than around it, so a border on a block flush with
    /// the pane's edge is visible rather than clipped away. It takes no part in
    /// layout — see `Block::border` — so a child pushed in only by `pad` may run
    /// under it, which is the ceiling that field already writes down.
    fn stroke(&mut self, x: i32, y: i32, w: i32, h: i32, c: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.fill(x, y, w, 1, c);
        self.fill(x, y + h - 1, w, 1, c);
        self.fill(x, y, 1, h, c);
        self.fill(x + w - 1, y, 1, h, c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A headless screenshot is either a real PNG or a legible refusal, never a
    /// black rectangle the parent process cannot tell from a hung editor.
    ///
    /// Ignored because it opens a window: it needs `SDL_VIDEODRIVER` set before
    /// SDL initialises, which is process-wide, and the other tests in here share
    /// the process. Run it alone:
    ///
    /// ```text
    /// cargo test -p zemacs-render -- --ignored --test-threads=1 headless
    /// ```
    #[test]
    #[ignore]
    fn a_headless_screenshot_is_a_png_or_says_why_not() {
        std::env::set_var("SDL_VIDEODRIVER", "dummy");
        let sdl = sdl3::init().expect("SDL init under the dummy video driver");
        let mut r = Renderer::new(&sdl, "zemacs-screenshot-test", 320, 200)
            .expect("a dummy-driver window");
        let path = std::env::temp_dir().join("zemacs-save-png-test.png");
        let _ = std::fs::remove_file(&path);
        // A colour nothing else would produce, so a pass means the file holds
        // the pixels we drew. Without this the Ok branch is satisfied by any
        // decodable PNG — including an all-zero buffer, which is exactly the
        // "black rectangle" failure this test is named after.
        let want = [200u8, 40, 90];
        r.fill(
            0,
            0,
            320,
            200,
            Color::RGB(want[0], want[1], want[2]),
        );
        match r.save_png(&path) {
            Ok(()) => {
                let bytes = std::fs::read(&path).expect("the file save_png claimed to write");
                assert_eq!(
                    &bytes[..8],
                    b"\x89PNG\r\n\x1a\n",
                    "wrote something that is not a PNG on backend {}",
                    r.backend()
                );
                // Decode it: a header alone would pass even if the row loop
                // miscounted `pitch` and truncated the image data.
                let mut reader = png::Decoder::new(std::io::Cursor::new(&bytes))
                    .read_info()
                    .expect("a decodable PNG");
                let mut px = vec![0; reader.output_buffer_size().unwrap()];
                let info = reader.next_frame(&mut px).expect("a full frame of pixels");
                assert!(info.width > 0 && info.height > 0);
                assert_eq!(
                    &px[..3],
                    &want,
                    "backend {} read back the wrong pixels — a screenshot that \
                     decodes but does not show the frame is the worst outcome, \
                     because nothing downstream can tell",
                    r.backend()
                );
                let _ = std::fs::remove_file(&path);
            }
            Err(e) => {
                // The contract the caller falls back on: the message names the
                // backend that would not cooperate.
                let msg = e.to_string();
                assert!(
                    msg.contains(&r.backend()),
                    "refusal must name the backend, got: {msg}"
                );
                assert!(!path.exists(), "left a half-written file behind: {msg}");
            }
        }
    }

    fn span(start: usize, end: usize, kind: HlKind) -> Span {
        Span { start, end, kind }
    }

    #[test]
    fn centering_counts_chars_not_bytes() {
        // 3 chars, 9 bytes. A byte-length assumption gives 1, which is wrong.
        assert_eq!(center_col("███", 11), 4);
        assert_eq!(center_col("abc", 11), 4);
        assert_eq!(center_col("╔═╗", 3), 0);
        // Wider than the window: clamp to the left edge rather than underflow.
        assert_eq!(center_col("████████", 4), 0);
    }

    /// The block is as wide as the widest thing in it, measured from the left
    /// edge in each case — a heading from the block's edge, an item from the
    /// key column. Get that wrong and either the headings hang out of the block
    /// or the hints overlap the longest label.
    #[test]
    fn the_menu_block_is_as_wide_as_its_widest_row() {
        let item = |label: &str, hint: &str| Dash::Item {
            key: 'f',
            label: label.into(),
            hint: hint.into(),
            selected: false,
        };
        let (key_w, body, hint) = menu_widths(&[item("Find file", "SPC f f")]);
        assert_eq!(key_w, 4); // one cell of key, three of gap
        assert_eq!(body, 4 + 9);
        assert_eq!(hint, 7 + HINT_PAD);

        // A heading is measured from the block's left edge, not the label's.
        let (_, body, _) = menu_widths(&[Dash::Heading("a-very-long-heading"), item("f", "")]);
        assert_eq!(body, 19);

        // Nothing has a hint: no hint column at all, rather than an empty gutter.
        let (_, _, hint) = menu_widths(&[item("Find file", "")]);
        assert_eq!(hint, 0);

        // Banners and blanks are prose and air; neither is part of the block.
        let (_, body, hint) = menu_widths(&[Dash::Banner("a very long tagline indeed".into()), Dash::Blank]);
        assert_eq!((body, hint), (0, 0));
    }

    #[test]
    fn span_crossing_a_line_boundary_is_clipped_and_reused() {
        // One comment span covering "b\nc" in "ab\ncd", i.e. chars 1..4.
        let spans = [span(1, 4, HlKind::Comment)];
        let (next, runs) = spans_for_line(&spans, 0, 0, 2); // line "ab"
        assert_eq!(runs, vec![(1, 2, HlKind::Comment)]);
        // Must NOT be consumed: it still covers the next line.
        assert_eq!(next, 0);
        let (next, runs) = spans_for_line(&spans, next, 3, 5); // line "cd"
        assert_eq!(runs, vec![(0, 1, HlKind::Comment)]);
        assert_eq!(next, 0);
        // A line past its end finally retires it.
        let (next, runs) = spans_for_line(&spans, next, 6, 8);
        assert!(runs.is_empty());
        assert_eq!(next, 1);
    }

    #[test]
    fn span_walk_is_monotonic_across_lines() {
        let spans = [
            span(0, 2, HlKind::Keyword),
            span(3, 5, HlKind::String),
            span(6, 9, HlKind::Number),
        ];
        let (next, runs) = spans_for_line(&spans, 0, 0, 5);
        assert_eq!(
            runs,
            vec![(0, 2, HlKind::Keyword), (3, 5, HlKind::String)]
        );
        assert_eq!(next, 0);
        let (next, runs) = spans_for_line(&spans, next, 6, 9);
        assert_eq!(runs, vec![(0, 3, HlKind::Number)]);
        assert_eq!(next, 2); // the first two are behind us
        assert!(spans_for_line(&spans, next, 20, 25).1.is_empty());
    }

    #[test]
    fn empty_span_list_is_fine() {
        let (next, runs) = spans_for_line(&[], 0, 0, 10);
        assert_eq!(next, 0);
        assert!(runs.is_empty());
    }

    // --- wide characters --------------------------------------------------
    //
    // What a cell *is* belongs to `zemacs_core::display` and is tested there,
    // because `j` and `k` read the same functions. These are the renderer's own
    // consequences of it.

    /// Emoji are the case that used to walk the cursor off the end of a line:
    /// four of them are eight cells, not four, so the cursor on the third lands
    /// on the second row of a four-column pane.
    #[test]
    fn the_cursor_follows_a_wide_character_across_a_wrap() {
        let cells = expand_line("😀😀😀😀", 4);
        assert_eq!(cells.len(), 8);
        let breaks = wrap_breaks(&cells, 4);
        assert_eq!(breaks.len(), 2);
        assert_eq!(
            cursor_pos(visual_col(&cells, 3), &breaks, cells.len(), 4),
            (1, 2)
        );
    }

    /// Chrome measures in cells too — a CJK candidate that fit "by character
    /// count" would run off the end of its box.
    #[test]
    fn chrome_measures_wide_text_in_cells() {
        assert_eq!(truncate("日本語", 6), "日本語");
        assert_eq!(truncate("日本語", 5), "日本…");
        // Cut at 4: 日本 is 4 cells, so only 日 plus the ellipsis fits in 3.
        assert_eq!(truncate("日本語", 4), "日…");
        // A wide character that would only half fit is dropped, never halved.
        assert_eq!(truncate("a漢b", 3), "a…");
        assert_eq!(center_col("日本", 10), 3);
    }

    // --- overlays ---------------------------------------------------------

    fn overlay(id: u64, start: usize, end: usize) -> Overlay {
        Overlay {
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

    /// What a row would read as, so a substitution can be asserted on the text.
    fn text_of(cells: &[(char, usize)]) -> String {
        cells.iter().map(|&(c, _)| c).collect()
    }

    #[test]
    fn a_display_string_replaces_the_cells_it_covers() {
        let cells = expand_line("** heading", 4);
        // org-modern: the two stars become one glyph, and the space after them
        // is deliberately outside the range so the text does not move.
        let subs = vec![(0, 2, "◉".to_string())];
        let out = substitute(&cells, &subs);
        assert_eq!(text_of(&out), "◉ heading");
        // Every cell of the substitution is attributed to its start, so a
        // cursor anywhere inside the hidden range lands on the first of them...
        assert_eq!(visual_col(&out, 0), 0);
        assert_eq!(visual_col(&out, 1), 0);
        // ...and everything after it keeps a column of its own.
        assert_eq!(visual_col(&out, 2), 1);
        assert_eq!(visual_col(&out, 3), 2);
    }

    /// An image reserves blanks rather than drawing anything here: the blit
    /// happens over them, and reserving is what stops the text after an equation
    /// being painted on.
    #[test]
    fn a_substitution_can_be_wider_or_narrower_than_what_it_hides() {
        let cells = expand_line("see $x^2$ here", 4);
        let wide = substitute(&cells, &[(4, 9, " ".repeat(10))]);
        assert_eq!(text_of(&wide), format!("see{}here", " ".repeat(12)));
        let narrow = substitute(&cells, &[(4, 9, "x".to_string())]);
        assert_eq!(text_of(&narrow), "see x here");
        // The column the blit goes in, and the one the text after it resumes at.
        assert_eq!(visual_col(&narrow, 4), 4);
        assert_eq!(visual_col(&narrow, 9), 5);
    }

    #[test]
    fn an_empty_substitution_hides_the_text_entirely() {
        let cells = expand_line("secret", 4);
        assert_eq!(text_of(&substitute(&cells, &[(0, 6, String::new())])), "");
    }

    #[test]
    fn substitutions_are_applied_in_order_and_overlaps_are_dropped() {
        let cells = expand_line("abcdefgh", 4);
        let out = substitute(&cells, &[(1, 3, "X".into()), (5, 7, "Y".into())]);
        assert_eq!(text_of(&out), "aXdeYh");
        // The second starts inside the first: first start wins, and the loser is
        // ignored rather than half-applied.
        let out = substitute(&cells, &[(1, 5, "X".into()), (3, 7, "Y".into())]);
        assert_eq!(text_of(&out), "aXfgh");
    }

    #[test]
    fn tabs_inside_a_substitution_disappear_with_it() {
        let cells = expand_line("a\tb", 4);
        assert_eq!(text_of(&cells), "a   b");
        assert_eq!(text_of(&substitute(&cells, &[(1, 2, "-".into())])), "a-b");
    }

    #[test]
    fn overlay_runs_are_clipped_and_rebased_onto_the_line() {
        // A buffer where line 2 is chars [6, 10).
        let overlays = vec![overlay(1, 0, 20), overlay(2, 7, 8), overlay(3, 10, 12)];
        let runs = overlays_for_line(&overlays, 6, 10);
        assert_eq!(
            runs.iter().map(|&(s, e, o)| (o.id, s, e)).collect::<Vec<_>>(),
            // The third only touches the newline and the line after it.
            vec![(1, 0, 4), (2, 1, 2)]
        );
    }

    /// An empty line is `[start, start)`, so the half-open test rejects every
    /// overlay ever made and a blank line could carry none: the diagnostic on
    /// the empty line where the bracket went unclosed, the band org draws behind
    /// a separator, the mark in the gutter. Emacs draws all three.
    #[test]
    fn an_overlay_on_an_empty_line_is_still_on_it() {
        // Line 2 of "a\n\nb" is the blank one: chars [2, 2), with the newline it
        // owns at 2. An overlay put there spans that newline, because there is
        // nothing else on the line to span.
        let overlays = vec![overlay(1, 2, 3)];
        let runs = overlays_for_line(&overlays, 2, 2);
        // Zero-width, and that is the honest answer: there is no cell under it,
        // so a *face* still paints nothing. What this feeds is the payloads that
        // never needed a character — the band, the prefix, the gutter mark.
        assert_eq!(
            runs.iter().map(|&(s, e, o)| (o.id, s, e)).collect::<Vec<_>>(),
            vec![(1, 0, 0)]
        );
        // The sibling loop has to agree, or the line is styled by one of them
        // and measured by the other.
        let mut band = overlay(2, 2, 3);
        band.line_background = Some(HlKind::Code);
        band.gutter = Some("!".into());
        let banded = [band];
        let style = line_style(&banded, 2, 2);
        assert_eq!(style.background, Some(HlKind::Code));
        assert_eq!(style.gutter, Some(("!", None)));
    }

    /// The other three quarters of the same test: an empty line is the *only*
    /// place the half-open rule bends, and every boundary it protects is still
    /// where it was.
    #[test]
    fn the_empty_line_rule_does_not_leak_onto_lines_with_width() {
        // Ends exactly where the line starts: it belongs to the line before,
        // empty line or not.
        assert!(overlays_for_line(&[overlay(1, 0, 2)], 2, 2).is_empty());
        assert!(overlays_for_line(&[overlay(1, 0, 2)], 2, 6).is_empty());
        // Starts exactly at the end of a line that has width: it is on the
        // newline, which is the next line's business.
        assert!(overlays_for_line(&[overlay(1, 6, 8)], 2, 6).is_empty());
        assert_eq!(line_style(&[overlay(1, 6, 8)], 2, 6), LineStyle::default());
        // Zero-length, on the empty line, at its start: still nothing. It ends
        // where it begins, and "ended before this line" is the same rule.
        assert!(overlays_for_line(&[overlay(1, 2, 2)], 2, 2).is_empty());
        // An overlay reaching *through* the blank line from an earlier one was
        // never the broken case, and is still found.
        assert_eq!(overlays_for_line(&[overlay(1, 0, 9)], 2, 2).len(), 1);
    }

    #[test]
    fn the_most_recent_overlay_wins_per_attribute() {
        let mut first = overlay(1, 0, 4);
        first.face = Some(HlKind::Keyword);
        first.background = Some(HlKind::Modeline);
        let mut second = overlay(2, 2, 4);
        second.background = Some(HlKind::Comment); // no face of its own
        let overlays = vec![first, second];
        let runs = overlays_for_line(&overlays, 0, 4);
        let theme = Theme::default();
        let ink = |k| Some(theme.color(k, [0.0; 3]));
        let at = |src| overlay_face(&runs, src, &theme, [0.0; 3]);
        // Only the first covers cell 0.
        assert_eq!(
            at(0),
            (Some(HlKind::Keyword), ink(HlKind::Keyword), ink(HlKind::Modeline))
        );
        // Both cover cell 2: the later background wins, and the earlier
        // foreground survives because the later one never claimed it.
        assert_eq!(
            at(2),
            (Some(HlKind::Keyword), ink(HlKind::Keyword), ink(HlKind::Comment))
        );
        assert_eq!(overlay_face(&[], 0, &theme, [0.0; 3]), (None, None, None));
    }

    /// A literal colour is the terminal's, and it outranks a face for the same
    /// reason it exists: the child chose `#112233` and no entry of `face-list`
    /// says that. The face is still reported, because it picks the *font* — an
    /// overlay that is bold by face and red by grid is both.
    #[test]
    fn a_literal_colour_beats_a_face_name_on_the_same_overlay() {
        let mut o = overlay(1, 0, 4);
        o.face = Some(HlKind::Keyword);
        o.fg_rgb = Some([0.1, 0.2, 0.3]);
        o.bg_rgb = Some([0.4, 0.5, 0.6]);
        let overlays = vec![o];
        let runs = overlays_for_line(&overlays, 0, 4);
        assert_eq!(
            overlay_face(&runs, 0, &Theme::default(), [0.0; 3]),
            (
                Some(HlKind::Keyword),
                Some([0.1, 0.2, 0.3]),
                Some([0.4, 0.5, 0.6])
            )
        );
    }

    /// A pane's [`Metrics`] for the three counting functions, in the 20/15 em
    /// box every image test below measures in: a row 20 pixels tall offering 15
    /// of them above the baseline, roughly a 14pt monospace face.
    ///
    /// `line_h` and `ascent` reach nothing but [`image_rows`], so a buffer with
    /// nothing rasterised counts exactly the same rows whatever they are — which
    /// is why the tests that predate images pass an `Editor::new()` and ignore
    /// them.
    fn pane_metrics(ed: &Editor, cell_w: i32) -> Metrics<'_> {
        Metrics { editor: ed, cell_w, line_h: 20, ascent: 15 }
    }

    /// The same, in the `LH`/`CW` cell the click tests point into.
    fn click_metrics(ed: &Editor) -> Metrics<'_> {
        Metrics { editor: ed, cell_w: CW, line_h: LH, ascent: LH * 3 / 4 }
    }

    #[test]
    fn an_image_reserves_at_least_one_cell() {
        assert_eq!(image_cells(0, 10), 1);
        assert_eq!(image_cells(1, 10), 1);
        assert_eq!(image_cells(10, 10), 1);
        assert_eq!(image_cells(11, 10), 2);
        // A degenerate cell width must not divide by zero.
        assert_eq!(image_cells(11, 0), 11);
    }

    /// Rows of variable height, as the one integer they turned out to be.
    ///
    /// `line_h = 20`, `ascent = 15`: a row offers 15 pixels above the baseline
    /// and 5 below, which is roughly what a 14pt monospace face reports.
    #[test]
    fn an_image_claims_rows_above_its_baseline_and_none_below() {
        let rows = |h, depth| image_rows(h, depth, 20, 15);
        // Everything that fits under the ascent is one row — every inline
        // fragment, since `$x_1$` is typeset at the text's own size.
        assert_eq!(rows(0, 0), 1);
        assert_eq!(rows(15, 0), 1);
        // ...including one that is *taller than the line* but hangs the excess
        // below the baseline, which is exactly what `depth` is for. This is the
        // case the old `h <= line_h` test got wrong.
        assert_eq!(rows(19, 4), 1);
        // Past the ascent, whole rows, and they are claimed upward.
        assert_eq!(rows(16, 0), 2);
        assert_eq!(rows(35, 0), 2);
        assert_eq!(rows(36, 0), 3);
        // Depth is free: it lands in the last row's descender space.
        assert_eq!(rows(40, 5), 2);
        // Degenerate inputs must neither divide by zero nor go below one row.
        assert_eq!(rows(0, 99), 1);
        assert_eq!(image_rows(100, 0, 0, 15), 86);
    }

    /// The placement rule, spelled the way [`Renderer::draw_image`] computes it,
    /// so the two cannot drift: the image's baseline is the last row's baseline.
    #[test]
    fn a_tall_image_grows_into_its_own_rows_and_never_over_the_line_above() {
        let (line_h, ascent) = (20, 15);
        let iy = |h: i32, depth: i32| {
            let rows = image_rows(h as u32, depth as u32, line_h, ascent) as i32;
            (rows - 1) * line_h + ascent + depth - h
        };
        // An inline fragment sits on the baseline and hangs `depth` below it —
        // 15 - 12 = 3 pixels down from the top of its one row.
        assert_eq!(iy(12, 0), 3);
        assert_eq!(iy(19, 4), 0);
        // A display equation never starts above the top of the block it was
        // given, which is the whole point: `>= 0` is "does not paint over the
        // line above", and `< line_h` is "does not leave a blank row under it".
        for h in 1..400 {
            let top = iy(h, 0);
            assert!((0..line_h).contains(&top), "{h}px starts at {top}");
        }
    }

    /// An org buffer with a display equation typeset on line 1: 55 pixels tall
    /// with no depth, which in the 20/15 em box [`pane_metrics`] measures in is
    /// three rows.
    fn typeset(source: &str, height: u32, over: (usize, usize)) -> Editor {
        let mut ed = Editor::new();
        ed.buffer = Buffer::from_str(source);
        ed.buffer.line_numbers = Some(false); // no gutter: a column is a column
        ed.add_image(1, zemacs_core::Image { width: 40, height, depth: 0, rgba: Vec::new() });
        let ov = ed.make_overlay(over.0, over.1);
        ed.apply(zemacs_core::EditorCommand::Overlay(
            zemacs_core::OverlayEdit::Image(ov, Some(1)),
        ));
        ed
    }

    /// Both halves of [`evict_images`], and the second is the one worth a test.
    ///
    /// A texture for a bitmap core has finished with must go, or a session that
    /// previews its way down a long org file holds every equation it has ever
    /// shown in VRAM until it exits. That is the half a `retain` obviously does.
    ///
    /// The half a *wrong* retain gets wrong is the logo: it is live, and it is
    /// live through none of the roots a renderer would think to walk — no overlay
    /// and no scene names it, it simply belongs to the editor. Anything here that
    /// re-derived "still in use" from the buffer would evict it, and the symptom
    /// would be the dashboard's picture going missing some frames after startup,
    /// nowhere near this function. So the predicate is core's own answer and this
    /// is what pins it there.
    ///
    /// `None` textures throughout: the entries are what is being evicted, and a
    /// real one would need a window.
    #[test]
    fn a_texture_survives_exactly_as_long_as_the_bitmap_it_was_uploaded_from() {
        // Image 1 is live through an overlay; image 2 through the dashboard's
        // logo and nothing else; image 3 is an id core no longer has at all.
        let mut ed = typeset("$x^2$\n", 55, (0, 6));
        ed.add_image(2, zemacs_core::Image { width: 8, height: 8, depth: 0, rgba: Vec::new() });
        ed.dashboard.logo = Some(2);
        assert!(ed.has_image(1) && ed.has_image(2) && !ed.has_image(3));

        let mut cache: HashMap<ImageId, Option<Texture<'static>>> =
            [1, 2, 3].into_iter().map(|id| (id, None)).collect();
        evict_images(&mut cache, &ed);
        assert!(cache.contains_key(&1), "evicted a texture an overlay still names");
        assert!(cache.contains_key(&2), "evicted the dashboard's logo");
        assert!(!cache.contains_key(&3), "kept a texture whose bitmap core has dropped");
    }

    /// The counting side of an inline image, which is the half that was missing:
    /// the draw loop grew a line to hold its equation and [`line_rows`] charged
    /// it the rows its *text* needed, so the pane advertised a `viewport_lines`
    /// bigger than what it drew — and that is the number core clamps `scroll`
    /// against, so the view could run off the end of the file.
    ///
    /// The sibling of `a_scaled_line_claims_whole_extra_rows` and of
    /// `a_folded_line_occupies_no_row_but_is_still_a_line`: a fold is a height of
    /// zero, a scale is a height of two, and a display equation is a height its
    /// text has no opinion about at all.
    #[test]
    fn a_display_equation_is_counted_by_the_rows_it_grew_its_line_by() {
        let set = Settings { line_numbers: false, ..Settings::default() };
        let text = "intro\n$$x^2$$\nafter\ntail\n";
        // The fragment is line 1, chars 6..13.
        let ed = typeset(text, 55, (6, 13));
        let m = pane_metrics(&ed, 1);
        let plain = Buffer::from_str(text);

        // 55 pixels over a 15-pixel ascent and a 20-pixel row: one row for the
        // baseline and two claimed upward.
        assert_eq!(image_tall(m, &ed.buffer, 1), 3);
        assert_eq!(line_rows(m, &ed.buffer, 1, 40, false, 4), 3);
        // ...and only that line. Its neighbours are one row each, as before.
        assert_eq!(line_rows(m, &ed.buffer, 0, 40, false, 4), 1);
        assert_eq!(line_rows(m, &ed.buffer, 2, 40, false, 4), 1);

        // The number core clamps `scroll` against. Five rows of pane hold five
        // plain lines and three of these, because the equation eats three of the
        // five — so `len_lines - viewport_lines` stops the view two lines
        // earlier, which is where the last line is actually on screen.
        assert_eq!(visible_lines(m, &plain, 0, 5, 40, &set), 5);
        assert_eq!(visible_lines(m, &ed.buffer, 0, 5, 40, &set), 3);
        // A pane that cannot hold the equation at all still counts it as a line,
        // exactly as a line taller than the pane always has, or scrolling would
        // stop dead on it.
        assert_eq!(visible_lines(m, &ed.buffer, 1, 2, 40, &set), 1);

        // The fast path in `visible_lines` must not swallow this: truncation with
        // an image on a line is *not* one row per line, and skipping the walk is
        // what made the count the pane's full height regardless.
        assert!(ed.buffer.overlays().iter().any(reshapes_lines));

        // A fragment spanning several source lines is charged only the shortfall,
        // because the substitution already blanked one row per line it covers.
        // `\begin{equation}` is the case: three source lines, three rows wanted,
        // nothing extra to buy.
        let eq = typeset("intro\n\\begin{equation}\nx^2\n\\end{equation}\nafter\n", 55, (6, 40));
        let m = pane_metrics(&eq, 1);
        assert_eq!(image_tall(m, &eq.buffer, 1), 1, "two blank rows already bought");
        // ...and the continuation lines claim nothing of their own: the bitmap
        // belongs to the line it starts on.
        assert_eq!(image_tall(m, &eq.buffer, 2), 1);
        assert_eq!(image_tall(m, &eq.buffer, 3), 1);
        // ...unless those rows are folded away, as `org-latex` does to a display
        // fragment's source. A hidden row buys nothing, so the first line pays
        // for the whole picture — or the equation's lower rows land on the
        // line after the fold, which was a heading in the report.
        let mut folded = eq;
        let ov = folded.buffer.overlays()[0].id;
        folded.apply(zemacs_core::EditorCommand::Overlay(zemacs_core::OverlayEdit::Fold(ov, true)));
        let m = pane_metrics(&folded, 1);
        assert_eq!(image_tall(m, &folded.buffer, 1), 3, "folded rows are not bought rows");
        assert_eq!(line_rows(m, &folded.buffer, 2, 40, false, 4), 0, "the source rows are hidden");

        // No bitmap yet — the fragment has been marked and not rasterised — is a
        // line of ordinary text, which is what `display_subs` in core already
        // counts. Nothing claims a row it is not going to draw in.
        let mut cold = Editor::new();
        cold.buffer = Buffer::from_str(text);
        let ov = cold.make_overlay(6, 13);
        cold.apply(zemacs_core::EditorCommand::Overlay(
            zemacs_core::OverlayEdit::Image(ov, Some(1)),
        ));
        assert_eq!(image_tall(pane_metrics(&cold, 1), &cold.buffer, 1), 1);
    }

    /// The symptom, end to end: click the line under a display equation and
    /// point lands on *that* line.
    ///
    /// [`offset_at`] is the draw loop's twin and it spent one row on a line the
    /// draw loop spent three on, so every line below an equation was two rows
    /// out of step — click "after" and point landed on "intro", or on nothing at
    /// all past the end of the file.
    #[test]
    fn a_click_below_a_display_equation_lands_on_the_line_below_it() {
        let set = Settings { line_numbers: false, ..Settings::default() };
        let pane = Area { x: 0, y: 0, w: 40 * CW, h: 9 * LH + 2 * PAD };
        // 60 pixels in the LH/CW box `click_metrics` uses is three rows, the
        // same shape as the test above.
        let ed = typeset("intro\n$$x^2$$\nafter\n", 60, (6, 13));
        let buf = &ed.buffer;
        let m = click_metrics(&ed);
        assert_eq!(image_tall(m, buf, 1), 3);
        let win = Window {
            id: 0,
            buffer: buf.id,
            cursor: 0,
            scroll: 0,
            viewport_lines: 8,
            wrap_cols: 0,
            zoom: 100,
        };
        let doc = doc_rect(pane, STATUS, 0);
        let hit = |row: i32, col: i32| {
            offset_at(m, buf, &win, &set, pane, STATUS,
                      doc.x + col * CW + CW / 2, doc.y + row * LH + LH / 2)
        };

        // Row 0 is "intro" and rows 1, 2 and 3 are all the equation's line: the
        // draw loop grew it to hold the bitmap, so those rows belong to it and
        // to nothing else.
        assert_eq!(hit(0, 0), 0);
        for row in 1..=3 {
            let at = hit(row, 0);
            assert_eq!(buf.text.char_to_line(at), 1, "row {row} is the equation's");
        }
        // ...and "after" begins on row 4. This is the assertion that failed:
        // without the image counted it began on row 2, so a click on the line
        // the eye reads as "after" answered two lines above it.
        assert_eq!(hit(4, 0), buf.line_start(2), "'a' of after");
        assert_eq!(hit(4, 3), buf.line_start(2) + 3, "'e' of after");
        // Below the last line is still the end of the buffer, not a row inside
        // the equation.
        assert_eq!(hit(7, 0), buf.len_chars());
    }

    /// The rows past the end of the document: where they begin, and that a
    /// click in one of them is `point-max`.
    ///
    /// `scroll-past-end` is a *clamp* in core and nothing else — the renderer
    /// needed no change, because the draw loop and [`offset_at`] both stop at
    /// `len_lines()` and always have, so the rows below the last line hold no
    /// text and the gutter numbers none of them. That is the claim worth
    /// pinning, and it is pinned against the two things that changed a line's
    /// row count today: the first empty row has to sit under the *last drawn
    /// row*, which is three rows down a line carrying an equation and no rows
    /// down a line a fold is hiding. Count either wrong and the first "empty"
    /// row is a row the document still owns — which is the bug the image work
    /// fixed, one row-count later.
    #[test]
    fn the_rows_past_the_end_begin_under_the_last_drawn_row() {
        let set = Settings { line_numbers: false, ..Settings::default() };
        let pane = Area { x: 0, y: 0, w: 40 * CW, h: 9 * LH + 2 * PAD };
        // No trailing newline, so `last_line` is the rope's last line too and
        // the numbers below are about the file rather than about the phantom.
        let mut ed = typeset("intro\n$$x^2$$\nafter\nhead\nhidden\ntail", 60, (6, 13));
        // Fold "hidden" under "head", so line 4 spans a line and costs no row.
        let (head, hidden) = (ed.buffer.line_start(3), ed.buffer.line_start(4));
        let id = ed.make_overlay(head, hidden + 1);
        ed.apply(zemacs_core::EditorCommand::Overlay(
            zemacs_core::OverlayEdit::Fold(id, true),
        ));

        let buf = &ed.buffer;
        let m = click_metrics(&ed);
        assert_eq!(image_tall(m, buf, 1), 3, "the equation's line is three rows");
        assert_eq!(line_rows(m, buf, 4, 40 * CW, false, 4), 0, "folded away");

        let win = Window {
            id: 0,
            buffer: buf.id,
            cursor: 0,
            scroll: 0,
            viewport_lines: 8,
            wrap_cols: 0,
            zoom: 100,
        };
        let doc = doc_rect(pane, STATUS, 0);
        let hit = |win: &Window, row: i32| {
            offset_at(m, buf, win, &set, pane, STATUS,
                      doc.x + CW / 2, doc.y + row * LH + LH / 2)
        };
        let line_of = |at: usize| buf.text.char_to_line(at);

        // Row 0 is "intro", rows 1-3 the equation, row 4 "after", row 5 "head"
        // — and row 6 is "tail", because the folded line between them is spent
        // as a line and not as a row.
        assert_eq!(line_of(hit(&win, 4)), 2, "after");
        assert_eq!(line_of(hit(&win, 5)), 3, "head");
        assert_eq!(line_of(hit(&win, 6)), 5, "tail — the fold cost no row");
        // ...so row 7 is the first row past the end of the document, and a
        // click in it is the end of the buffer, exactly as a click under a
        // short file already was.
        assert_eq!(hit(&win, 7), buf.len_chars(), "point-max");
        assert_eq!(hit(&win, 8), buf.len_chars());

        // And scrolled all the way out, which is where core's new clamp stops:
        // the last line on the top row, every row under it empty. Nothing here
        // knows about the setting — it is the same loop, given a scroll offset
        // that used to be unreachable.
        let out = Window { scroll: buf.last_line(), ..win };
        assert_eq!(line_of(hit(&out, 0)), 5, "tail, alone on the top row");
        for row in 1..=8 {
            assert_eq!(hit(&out, row), buf.len_chars(), "row {row} is past the end");
        }
    }

    /// A folded line occupies no row, which is the one thing an overlay could
    /// not say before: every other payload swaps cells for cells, and this makes
    /// rows stop existing.
    ///
    /// Asserted through `visible_lines` rather than through `line_rows`, because
    /// the number that matters is the one core clamps `scroll` against — a fold
    /// that hid rows without also being counted as the buffer lines it spans
    /// would make the bottom of the file unreachable.
    #[test]
    fn a_folded_line_occupies_no_row_but_is_still_a_line() {
        let text = "a\nb\nc\nd\ne\nf\n";
        let set = Settings::default(); // truncating, one row per drawn line
        let plain = Buffer::from_str(text);
        let mut ed = Editor::new();
        let m = pane_metrics(&ed, 1);
        // Four rows of pane, nothing folded: four lines.
        assert_eq!(visible_lines(m, &plain, 0, 4, 20, &set), 4);

        // Fold "b" and "c" under "a" — chars 0..5 of "a\nb\nc\n…".
        ed.buffer = Buffer::from_str(text);
        let id = ed.make_overlay(0, 5);
        ed.apply(zemacs_core::EditorCommand::Overlay(
            zemacs_core::OverlayEdit::Fold(id, true),
        ));
        let m = pane_metrics(&ed, 1);
        // Six buffer lines now fit in four rows: a, (b), (c), d, e, f — the two
        // hidden ones cost nothing and are still counted, so `scroll` can step
        // past them.
        assert_eq!(visible_lines(m, &ed.buffer, 0, 4, 20, &set), 6);
        // The contrast, in a two-row pane: two lines without the fold, four
        // with it, because two of the four are free.
        assert_eq!(visible_lines(m, &plain, 0, 2, 20, &set), 2);
        assert_eq!(visible_lines(m, &ed.buffer, 0, 2, 20, &set), 4);
        // The head line is drawn, the two under it are not, the rest are.
        let folded = |l: usize| fold_hiding(ed.buffer.overlays(), ed.buffer.line_start(l));
        assert_eq!((folded(0), folded(1), folded(2), folded(3)),
                   (None, Some(0), Some(0), None));
        // ...and it says so, on the line that is still drawn.
        assert!(fold_starts_in(ed.buffer.overlays(), 0, 1));
        assert!(!fold_starts_in(ed.buffer.overlays(), 2, 3));
    }

    // --- typesetting ------------------------------------------------------

    /// The bound on the face cache, asserted where it is actually enforced.
    /// Every other number in this file is layout; this one is memory.
    #[test]
    fn a_scale_is_snapped_to_one_of_the_few_sizes_a_face_opens_at() {
        assert_eq!(scale_step(100), 100);
        assert_eq!(scale_step(150), 150);
        // Nearest, not next up: 1.4 is a 1.5 and 1.1 is body size. A config
        // asking for a size between two steps gets the closer one rather than a
        // font of its own.
        assert_eq!(scale_step(140), 150);
        assert_eq!(scale_step(110), 100);
        assert_eq!(scale_step(113), 125);
        // Out of range clamps rather than opening a face nobody budgeted for.
        assert_eq!(scale_step(1), 100);
        assert_eq!(scale_step(4000), 200);
        // ...and the declared bound covers the whole key space, which is the
        // claim `Renderer::faces` makes in prose: a step, a weight, a slant and
        // a family, so eight faces per step and not four.
        assert_eq!(MAX_FACES, SCALE_STEPS.len() * 2 * 2 * 2);
        assert!(SCALE_STEPS.contains(&100), "body size must be a step");
    }

    /// A scaled line's grid: wider cells, fewer columns, more rows — and every
    /// one of them a whole number, which is the entire design. Nothing in the
    /// renderer ever holds a fractional row height.
    #[test]
    fn a_scaled_line_is_wider_and_taller_by_whole_cells() {
        // A hundred pixels of text width and a ten-pixel cell.
        let at = |pct| {
            line_box(
                &LineStyle {
                    scale: pct,
                    ..Default::default()
                },
                100,
                10,
            )
        };
        // Body size, and the case that matters most: identical to what this was
        // before any of it existed. `0` is "nothing claimed a size".
        let body = LineBox { cw: 10, tall: 1, indent: 0, cols: 10 };
        assert_eq!(at(0), body);
        assert_eq!(at(100), body);
        // 1.5×: fifteen-pixel cells, so six fit where ten did, and the line
        // claims two rows because its em box is one and a half of them.
        assert_eq!(at(150), LineBox { cw: 15, tall: 2, indent: 0, cols: 6 });
        // 2× is *still* two rows — `ceil`, so nothing between 1 and 2 costs a
        // third — and 2.5× is three.
        assert_eq!(at(200), LineBox { cw: 20, tall: 2, indent: 0, cols: 5 });
        assert_eq!(at(250), LineBox { cw: 25, tall: 3, indent: 0, cols: 4 });
        // A degenerate cell must not make a zero-wide one two divisions later.
        assert_eq!(line_box(&LineStyle::default(), 100, 0).cw, 1);
    }

    /// A prefix takes its own width off the front, and the columns left over are
    /// the ones every loop downstream counts in — which is what makes a wrapped
    /// quotation line up under itself instead of under the pane's edge.
    #[test]
    fn a_line_prefix_takes_columns_off_the_front() {
        let quote = |scale| LineStyle {
            scale,
            prefix: Some(("| ", None)),
            ..Default::default()
        };
        assert_eq!(
            line_box(&quote(0), 100, 10),
            LineBox { cw: 10, tall: 1, indent: 20, cols: 8 }
        );
        // Measured in the line's *own* cells, so an indented heading is indented
        // by heading-sized ones and its bar lines up with its type.
        assert_eq!(
            line_box(&quote(150), 100, 10),
            LineBox { cw: 15, tall: 2, indent: 30, cols: 4 }
        );
    }

    /// The property this one exists *because of*: a gutter mark must be invisible
    /// to layout. A diagnostic dot arrived as a `line-prefix` first, and that put
    /// every marked line a column out from the code around it — so the whole
    /// claim of `gutter` is that this box is the unmarked one, byte for byte.
    #[test]
    fn a_gutter_mark_takes_no_columns_off_the_line() {
        let marked = LineStyle {
            gutter: Some(("●", Some(HlKind::Constant))),
            ..Default::default()
        };
        assert_eq!(
            line_box(&marked, 100, 10),
            line_box(&LineStyle::default(), 100, 10)
        );
        // And a line wearing both is indented by the prefix alone.
        let both = LineStyle { prefix: Some(("| ", None)), ..marked };
        assert_eq!(line_box(&both, 100, 10).indent, 20);
    }

    /// The line attributes, resolved the way the draw loop resolves them.
    #[test]
    fn line_attributes_take_the_widest_scale_and_the_latest_of_the_rest() {
        let mut small = overlay(1, 0, 4);
        small.scale = Some(125);
        small.line_background = Some(HlKind::Code);
        let mut big = overlay(2, 2, 4);
        big.scale = Some(150);
        let mut last = overlay(3, 0, 4);
        last.scale = Some(100);
        last.line_background = Some(HlKind::Comment);
        let all = [small, big, last];
        let style = line_style(&all, 0, 4);
        // The widest wins rather than the latest, and it is the one place this
        // file departs from "most recent wins": the row block has to hold every
        // run on the line, so a later body-size overlay must not be able to clip
        // an earlier heading's glyphs into the line underneath.
        assert_eq!(style.scale, 150);
        // Everything else is last-wins, exactly as a face is.
        assert_eq!(style.background, Some(HlKind::Comment));
        // An overlay that only *touches* the line still styles it: that is what
        // lets org scale a heading with an overlay over its stars.
        let mut stars = overlay(4, 0, 1);
        stars.scale = Some(200);
        let one = [stars];
        assert_eq!(line_style(&one, 0, 40).scale, 200);
        assert_eq!(line_style(&[], 0, 4), LineStyle::default());
    }

    /// Weight and slant stack per attribute the way a face does — and `normal`
    /// is a claim, which is the whole reason they are tri-state.
    #[test]
    fn weight_and_slant_stack_per_attribute_like_a_face() {
        let mut first = overlay(1, 0, 4);
        first.bold = Some(true);
        first.italic = Some(true);
        let mut second = overlay(2, 2, 4);
        second.bold = Some(false); // upright, deliberately
        let both = [first, second];
        let runs = overlays_for_line(&both, 0, 4);
        let plain = FaceStyle::default();
        assert_eq!(overlay_emphasis(&runs, 0, plain), (true, true));
        // The later overlay takes the bold off and leaves the italic alone,
        // which is the difference between `Some(false)` and `None`.
        assert_eq!(overlay_emphasis(&runs, 2, plain), (false, true));
        assert_eq!(overlay_emphasis(&[], 0, plain), (false, false));
    }

    /// The face the theme styled is the bottom of that same stack, which is the
    /// whole of how `(set-face "keyword" ... :bold t)` reaches a glyph.
    #[test]
    fn a_styled_face_is_the_bottom_of_the_emphasis_stack() {
        let bold_face = FaceStyle { bold: true, italic: false };
        // Nothing overlaying it: the face is the answer.
        assert_eq!(overlay_emphasis(&[], 0, bold_face), (true, false));

        let mut says_nothing = overlay(1, 0, 4);
        says_nothing.italic = Some(true); // and nothing about weight
        let quiet = [says_nothing];
        let runs = overlays_for_line(&quiet, 0, 4);
        // Bold from the face, italic from the overlay — they stack rather than
        // one winning the whole cell.
        assert_eq!(overlay_emphasis(&runs, 0, bold_face), (true, true));

        // An overlay that says `normal` out loud still straightens it, which is
        // the reason the overlays are tri-state at all.
        let mut says_upright = overlay(2, 0, 4);
        says_upright.bold = Some(false);
        let loud = [says_upright];
        let runs = overlays_for_line(&loud, 0, 4);
        assert_eq!(overlay_emphasis(&runs, 0, bold_face), (false, false));
    }

    /// The counting side of a scaled line. `visible_lines` and `line_rows` have
    /// to spend the same rows on it that the draw loop does, or `scroll` clamps
    /// against a screen nobody is looking at.
    ///
    /// The same thing `a_folded_line_occupies_no_row_but_is_still_a_line`
    /// asserts, pointing the other way: a fold is a height of zero and a scale
    /// is a height of two.
    #[test]
    fn a_scaled_line_claims_whole_extra_rows() {
        let text = "one\ntwo\nthree\nfour\n";
        let set = Settings::default(); // truncating, one row per body line
        let plain = Buffer::from_str(text);
        let mut ed = Editor::new();
        ed.buffer = Buffer::from_str(text);
        // Over "one" alone — a heading's stars, in the shape org-modern uses.
        let id = ed.make_overlay(0, 3);
        ed.apply(zemacs_core::EditorCommand::Overlay(
            zemacs_core::OverlayEdit::Scale(id, Some(150)),
        ));

        // A hundred pixels of text at a ten-pixel cell. Four rows of pane: the
        // heading eats two of them, so three buffer lines are on screen where
        // four were.
        let m = pane_metrics(&ed, 10);
        assert_eq!(visible_lines(m, &plain, 0, 4, 100, &set), 4);
        assert_eq!(visible_lines(m, &ed.buffer, 0, 4, 100, &set), 3);
        // ...and everything below it has moved down by the row it took: the
        // rows spent before line 1 are 1 without the scale and 2 with it.
        let spent = |b: &Buffer| line_rows(m, b, 0, 100, false, set.tab_width);
        assert_eq!(spent(&plain), 1);
        assert_eq!(spent(&ed.buffer), 2);
        // Per line, not per buffer: only the line the overlay touches grew.
        assert_eq!(line_rows(m, &ed.buffer, 0, 100, false, 4), 2);
        assert_eq!(line_rows(m, &ed.buffer, 1, 100, false, 4), 1);
        // A scale of exactly body size is not a scale, so the fast path in
        // `visible_lines` is still allowed to skip the whole walk.
        ed.apply(zemacs_core::EditorCommand::Overlay(
            zemacs_core::OverlayEdit::Scale(id, Some(100)),
        ));
        assert!(!ed.buffer.overlays().iter().any(reshapes_lines));
        let m = pane_metrics(&ed, 10);
        assert_eq!(visible_lines(m, &ed.buffer, 0, 4, 100, &set), 4);
    }

    /// A click on a typeset line reads *that line's* grid. The draw loop and
    /// [`offset_at`] are twins, and a scale is the newest way for them to come
    /// apart: a heading's cells are wider and its rows are taller, so a pointer
    /// halfway across one is not halfway along its text.
    #[test]
    fn a_click_on_a_scaled_line_reads_its_own_grid() {
        let set = Settings {
            line_numbers: false, // no gutter, so a column is a column
            ..Settings::default()
        };
        let pane = Area { x: 0, y: 0, w: 40 * CW + 2 * PAD, h: 9 * LH + 2 * PAD };
        let mut ed = Editor::new();
        ed.buffer = Buffer::from_str("HEADING\nbody text\n");
        let id = ed.make_overlay(0, 7);
        ed.apply(zemacs_core::EditorCommand::Overlay(
            zemacs_core::OverlayEdit::Scale(id, Some(200)),
        ));
        let buf = &ed.buffer;
        let win = Window {
            id: 0,
            buffer: buf.id,
            cursor: 0,
            scroll: 0,
            viewport_lines: 8,
            wrap_cols: 0,
            zoom: 100,
        };
        let doc = doc_rect(pane, STATUS, 0);
        let m = click_metrics(&ed);
        // A pixel, rather than a column: which column it is, is the question.
        let hit = |row: i32, px: i32| {
            offset_at(m, buf, &win, &set, pane, STATUS,
                      doc.x + px, doc.y + row * LH + LH / 2)
        };

        // The heading's cells are twice as wide, so the character under a
        // pointer two body-cells along is the *first* one, not the third.
        assert_eq!(hit(0, CW + CW / 2), 0, "still 'H' at 2x");
        assert_eq!(hit(0, 2 * CW + CW / 2), 1, "'E'");
        // The heading owns both of the first two rows, so row 1 is still it...
        assert_eq!(hit(1, CW / 2), 0);
        // ...and the body line only begins on the third.
        assert_eq!(hit(2, CW / 2), buf.line_start(1));
        assert_eq!(hit(2, CW + CW / 2), buf.line_start(1) + 1, "body is 1x again");
    }

    /// The which-key panel is a *grid*, and this is all there is to it: how
    /// short can it be and still fit across the window.
    #[test]
    fn a_which_key_panel_is_as_short_as_the_window_is_wide() {
        // Eight `f +file`-sized entries: 9 cells each, 11 with the gutter.
        let rows = |cols, room| which_key_rows(9, 8, cols, room);
        assert_eq!(rows(120, 10), 1); // ten columns fit: one row
        assert_eq!(rows(44, 10), 2); // four fit: two rows
        assert_eq!(rows(30, 10), 4); // two fit
        // Narrower than one column still draws one per row rather than none.
        assert_eq!(rows(4, 10), 8);
        assert_eq!(rows(0, 10), 8);
        // ...and never taller than the room above the status line. The tail is
        // dropped; Lisp has already said how many it left out.
        assert_eq!(rows(30, 3), 3);
        assert_eq!(rows(30, 0), 1);
        // A degenerate width must not divide by zero.
        assert_eq!(which_key_rows(0, 3, 0, 10), 3);
    }

    // --- corfu ------------------------------------------------------------

    /// A caret `row` rows down a window `LH * 20` tall, in the usual cell.
    fn caret_at(row: i32) -> Caret {
        Caret { x: 10 * CW, y: row * LH, cw: CW, row_h: LH }
    }

    /// The window every test below measures against: 20 rows of text and a
    /// status strip under them.
    const POPUP_H: i32 = 20 * LH + STATUS;

    #[test]
    fn a_completion_popup_hangs_below_the_caret_while_there_is_room_under_it() {
        let b = point_popup(caret_at(2), 80 * CW, POPUP_H, STATUS, LH, 12, 5);
        assert_eq!(b.rows, 5, "all five fit under a caret near the top");
        assert_eq!(b.y, 3 * LH, "the row after the caret's, not over it");
        assert_eq!(b.x, 10 * CW, "and it starts at the caret");
    }

    #[test]
    fn a_completion_popup_flips_above_the_caret_rather_than_shrinking_against_the_bottom() {
        // Two rows left below, five candidates: the box goes up, because a
        // popup is most wanted exactly where you cannot see what comes next.
        let b = point_popup(caret_at(18), 80 * CW, POPUP_H, STATUS, LH, 12, 5);
        assert_eq!(b.rows, 5);
        assert!(b.y + b.h <= 18 * LH, "it must not cover the line being typed on");
    }

    #[test]
    fn a_completion_popup_never_hangs_off_the_right_edge() {
        // A caret three cells from the right, a box ten times wider than that.
        let w = 40 * CW;
        let caret = Caret { x: 37 * CW, y: 0, cw: CW, row_h: LH };
        let b = point_popup(caret, w, POPUP_H, STATUS, LH, 30, 4);
        assert!(b.x >= 0 && b.x + b.w <= w, "clamped, not overflowing: {b:?}");
        // Moved rather than narrowed: a box that changed width as you typed
        // across a line would read as broken.
        assert_eq!(b.w, point_popup(caret_at(0), 80 * CW, POPUP_H, STATUS, LH, 30, 4).w);
        // The one case where it *is* narrowed, because there is no alternative:
        // a window narrower than the box. `x` still lands on the left edge
        // rather than going negative.
        let tiny = point_popup(caret, 20 * CW, POPUP_H, STATUS, LH, 30, 4);
        assert_eq!((tiny.x, tiny.w), (0, 20 * CW));
    }

    #[test]
    fn the_right_click_menu_flips_at_an_edge_rather_than_sliding_out_from_the_pointer() {
        let (w, h) = (80 * CW, 20 * LH);
        let menu = |x, y| ContextMenu { x, y, ..Default::default() };

        // Room for it: the pointer is the top-left corner, which is what every
        // platform does.
        let b = context_menu_box(&menu(4 * CW, 2 * LH), w, h, CW, LH);
        assert_eq!((b.x, b.y), (4 * CW, 2 * LH));

        // Against the bottom-right: flipped, so the box is still under the hand
        // and entirely on screen.
        let b = context_menu_box(&menu(w - CW, h - LH), w, h, CW, LH);
        assert!(b.x + b.w <= w && b.y + b.h <= h, "off the edge: {b:?}");
        assert!(b.x < w - CW && b.y < h - LH, "flipped, not shoved: {b:?}");

        // And a window too small for either placement still yields a box on
        // screen rather than a negative origin.
        let b = context_menu_box(&menu(0, 0), 4 * CW, 2 * LH, CW, LH);
        assert!(b.x >= 0 && b.y >= 0, "{b:?}");
    }

    #[test]
    fn a_candidate_row_splits_into_three_columns_and_degrades_to_one() {
        let r = Row::parse("function\tformat!\tmacro");
        assert_eq!((r.kind, r.label, r.detail), (HlKind::Function, "format!", "macro"));
        assert_eq!(r.badge(), "ƒ");

        // A kind the face table does not know, and a candidate with no detail:
        // both are well-formed rows, not errors.
        let r = Row::parse("nonsense\tfoo\t");
        assert_eq!((r.kind, r.label, r.detail), (HlKind::Default, "foo", ""));

        // ...and a bare string, which is what a caller that knows nothing about
        // the columns produces. All label — never a kind, or `foo` would draw
        // as an unnamed face and lose its own name.
        let r = Row::parse("foo_bar");
        assert_eq!((r.kind, r.label, r.detail), (HlKind::Default, "foo_bar", ""));
    }

    #[test]
    fn a_completion_popup_with_no_room_either_side_asks_for_no_rows_at_all() {
        // A window two rows tall: nothing fits above or below without covering
        // the caret, and the caller draws nothing rather than a box over point.
        let b = point_popup(caret_at(0), 80 * CW, LH + STATUS, STATUS, LH, 12, 5);
        assert_eq!(b.rows, 0);
    }

    #[test]
    fn a_completion_popup_is_as_wide_as_its_widest_candidate_up_to_a_ceiling() {
        let wide = |widest| point_popup(caret_at(0), 400 * CW, POPUP_H, STATUS, LH, widest, 3).w;
        assert_eq!(wide(12), 12 * CW + 2 * PAD);
        assert_eq!(wide(0), CW + 2 * PAD, "an empty row still gets a box");
        assert_eq!(
            wide(500),
            POINT_POPUP_COLS as i32 * CW + 2 * PAD,
            "a candidate that is really a signature stops widening the box"
        );
    }

    // --- line overflow ----------------------------------------------------

    /// The glyphs a row shows, so a wrap can be asserted on what you'd read.
    fn row_text(cells: &[(char, usize)], (s, e): (usize, usize)) -> String {
        cells[s..e].iter().map(|&(c, _)| c).collect()
    }

    /// The rows of a real cell list, which is what the draw loop walks.
    fn rows_of(cells: &[(char, usize)], cols: usize) -> Vec<(usize, usize)> {
        wrap_rows(&wrap_breaks(cells, cols), cells.len()).collect()
    }

    /// `n` cells with no break opportunity in them, for the tests below that
    /// are about *cells* rather than about words — where a row breaks is
    /// `wrap_breaks`' own test, in `crates/core/src/display.rs`, and every case
    /// here would only be restating it.
    fn unbroken(n: usize) -> Vec<(char, usize)> {
        (0..n).map(|i| ('x', i)).collect()
    }

    /// `visible_lines` for `text` wrapped in a `cols`-wide, `rows`-tall pane —
    /// the path the renderer actually takes, so a wrap measured in the wrong
    /// unit shows up here rather than only in the helper it was measured with.
    ///
    /// A cell one pixel wide throughout the tests below, which is what makes a
    /// pixel width and a column count the same number and keeps every assertion
    /// readable. A scaled line is the one place that matters — see
    /// `a_scaled_line_is_wider_and_taller_by_whole_cells`, which uses a real
    /// cell so the arithmetic has somewhere to go wrong.
    fn wrapped_lines(text: &str, rows: usize, cols: usize) -> usize {
        let set = Settings {
            line_overflow: LineOverflow::Wrap,
            ..Settings::default()
        };
        let ed = Editor::new();
        visible_lines(pane_metrics(&ed, 1), &Buffer::from_str(text), 0, rows, cols as i32, &set)
    }

    #[test]
    fn an_unbreakable_line_still_wraps_into_whole_rows_of_the_panes_width() {
        let rows = |n: usize, w: usize| rows_of(&unbroken(n), w);
        // Narrower than the pane: one row, and it is the whole line.
        assert_eq!(rows(3, 4), vec![(0, 3)]);
        // Exactly the pane: still one row. A second, empty one would look like
        // a blank line in the file.
        assert_eq!(rows(4, 4), vec![(0, 4)]);
        // One over: the overflow gets a row of its own.
        assert_eq!(rows(5, 4), vec![(0, 4), (4, 5)]);
        // Three panefuls: three full rows, no fourth.
        assert_eq!(rows(12, 4), vec![(0, 4), (4, 8), (8, 12)]);
        assert_eq!(rows(13, 4), vec![(0, 4), (4, 8), (8, 12), (12, 13)]);
        // Empty line: one row to hold the cursor and the gutter number.
        assert_eq!(rows(0, 4), vec![(0, 0)]);
        for (n, w) in [(3, 4), (4, 4), (5, 4), (12, 4), (0, 4), (7, 3)] {
            // Every row is inside the line and they tile it end to end.
            assert_eq!(rows(n, w).last().unwrap().1, n, "{n}/{w}");
            assert!(rows(n, w).windows(2).all(|p| p[0].1 == p[1].0), "{n}/{w}");
            assert!(rows(n, w).iter().all(|&(s, e)| e - s <= w), "{n}/{w}");
        }
        // ...and the invariant that survives word wrap: rows still tile the
        // line end to end, they are just no longer all the pane's width.
        let cells = expand_line("the quick brown fox jumps", 4);
        let rows = rows_of(&cells, 10);
        assert_eq!(rows.first().unwrap().0, 0);
        assert_eq!(rows.last().unwrap().1, cells.len());
        assert!(rows.windows(2).all(|p| p[0].1 == p[1].0));
        assert!(rows.iter().all(|&(s, e)| e - s <= 10));
    }

    #[test]
    fn a_degenerate_pane_width_terminates() {
        // Zero columns: a pane narrower than its own gutter. Dividing by it is
        // the infinite loop; one empty row is the answer that lets the caller
        // move on to the next line.
        let long = unbroken(500);
        assert_eq!(rows_of(&long, 0), vec![(0, 500)]);
        assert_eq!(rows_of(&unbroken(0), 0), vec![(0, 0)]);
        assert_eq!(truncation_marker(500, 0), None); // nowhere to put it
        assert_eq!(cursor_pos(7, &[0], 500, 0), (0, 0));
        // One column: one row per character, and it does terminate.
        assert_eq!(
            rows_of(&unbroken(5), 1),
            vec![(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)]
        );
        assert_eq!(truncation_marker(5, 1), Some(0));
    }

    #[test]
    fn wrapping_measures_display_cells_not_source_chars() {
        // "a\tb" is 3 source chars but 5 cells: 'a', three spaces to the tab
        // stop, 'b'. Wrapping the chars would fit it on one 4-column row.
        let cells = expand_line("a\tb", 4);
        assert_eq!(cells.len(), 5);
        let rows = rows_of(&cells, 4);
        assert_eq!(rows.len(), 2);
        assert_eq!(row_text(&cells, rows[0]), "a   ");
        assert_eq!(row_text(&cells, rows[1]), "b");
        // ...and the cell that starts row 1 still points at its source char.
        assert_eq!(cells[rows[1].0].1, 2);
        // Same at the call site, which is what a source-char implementation
        // would actually get wrong: "a\tb" costs two of the pane's twenty rows
        // where the three-character "abc" costs one, so half as many of them
        // fit. Measured on a file that fills the pane, since a file that does
        // not is answered by its own length whatever its lines cost.
        assert_eq!(wrapped_lines(&"a\tb\n".repeat(20), 20, 4), 10);
        assert_eq!(wrapped_lines(&"abc\n".repeat(20), 20, 4), 20);
    }

    #[test]
    fn wrapping_measures_characters_not_bytes() {
        // 5 chars, 10 bytes. A byte count wraps this into 4 rows and slices a
        // codepoint in half doing it.
        let cells = expand_line("ααααα", 4);
        assert_eq!(cells.len(), 5);
        let rows = rows_of(&cells, 3);
        assert_eq!(rows.len(), 2);
        assert_eq!(row_text(&cells, rows[0]), "ααα");
        assert_eq!(row_text(&cells, rows[1]), "αα");
        // Box-drawing art from the dashboard banner, same story.
        let cells = expand_line("███████╗", 4);
        assert_eq!(cells.len(), 8);
        assert_eq!(rows_of(&cells, 8).len(), 1);
        assert_eq!(rows_of(&cells, 4).len(), 2);
        // At the call site: ten Greek letters are ten cells and twenty bytes, so
        // a byte-measured pane wraps them into five rows instead of three and
        // fits four of them in twenty rows where seven belong — and answers the
        // same as the ASCII line beside it, which is the property.
        assert_eq!(wrapped_lines(&"αααααααααα\n".repeat(20), 20, 4), 7);
        assert_eq!(wrapped_lines(&"aaaaaaaaaa\n".repeat(20), 20, 4), 7);
        // Three cells is one row; three bytes would be two.
        assert_eq!(wrapped_lines(&"ααα\n".repeat(20), 20, 4), 20);
    }

    #[test]
    fn the_marker_replaces_the_last_column_only_when_text_is_hidden() {
        assert_eq!(truncation_marker(9, 10), None); // fits with room to spare
        assert_eq!(truncation_marker(10, 10), None); // fits exactly: no lie
        assert_eq!(truncation_marker(11, 10), Some(9)); // last column, not the 11th
        assert_eq!(truncation_marker(500, 10), Some(9));
        assert_eq!(truncation_marker(0, 10), None);
        // It lands *inside* the pane: the whole point is that it is not itself
        // the overflow it warns about.
        let cols = 30;
        let mc = truncation_marker(500, cols).unwrap();
        assert!(mc < cols);
        let pane = Area { x: 0, y: 0, w: 2 * PAD + cols as i32 * CW, h: 600 };
        let doc = doc_rect(pane, mh(), 0);
        assert!(doc.x + (mc as i32 + 1) * CW <= pane.x + pane.w);
        // And it takes the place of a character rather than following one: the
        // glyphs drawn plus the marker are exactly one paneful.
        assert_eq!(mc + 1, cols);
    }

    #[test]
    fn a_wrapped_offset_round_trips_to_its_row_and_column() {
        // Three lines, and the third is the one word wrap made interesting: its
        // rows are not all the pane's width, so a `vc / cols` round trip would
        // put the cursor on the wrong row.
        for (text, cols) in [("abcdefghij", 4), ("\tfn main() {", 5), ("aaa bb cc dddd", 10)] {
            let cells = expand_line(text, 4);
            let breaks = wrap_breaks(&cells, cols);
            let rows = rows_of(&cells, cols);
            for vc in 0..cells.len() {
                let (r, c) = cursor_pos(vc, &breaks, cells.len(), cols);
                assert!(c < cols, "{text:?} {vc} -> {r},{c}");
                assert_eq!(rows[r].0 + c, vc, "{text:?} {vc} -> {r},{c}");
                assert!(vc >= rows[r].0 && vc < rows[r].1, "{text:?} {vc} -> {r},{c}");
            }
        }
    }

    #[test]
    fn the_cursor_past_the_last_column_is_parked_in_the_margin() {
        // End of a line that exactly fills its last row: cell 8 belongs to a
        // row this line does not own, so it comes back to the trailing margin
        // of row 1 rather than landing on the next buffer line.
        let two_rows = [0usize, 4];
        assert_eq!(cursor_pos(8, &two_rows, 8, 4), (1, 4));
        assert_eq!(cursor_pos(7, &two_rows, 8, 4), (1, 3)); // the last character
        // Truncated: the cursor is somewhere off to the right, and the margin
        // is the only place left to say so. Never past it.
        for vc in [31, 500] {
            assert_eq!(cursor_pos(vc, &[0], 30, 30), (0, 30));
        }
        assert_eq!(cursor_pos(0, &[0], 30, 30), (0, 0));
        // A margin cursor is still inside its pane once trimmed — this is the
        // arithmetic `draw_cursor` protects.
        let cols = 30i32;
        let pane = Area { x: 0, y: 0, w: 2 * PAD + cols * CW, h: 600 };
        let doc = doc_rect(pane, mh(), 0);
        let x = doc.x + cols * CW;
        assert!(x < pane.x + pane.w, "the margin is inside the pane");
        assert!(CW.min(pane.x + pane.w - x) > 0, "and wide enough to see");
    }

    #[test]
    fn a_selection_is_clipped_to_each_row_it_crosses() {
        // The caller passes the row's *end*, which for the highlight is the
        // pane's right edge — see the note at the call site.
        let span = |sel, rs: usize, cols: usize| row_span(sel, rs, rs + cols);
        // Cells 2..9 of a line wrapped at 4: part of row 0, all of row 1, part
        // of row 2.
        assert_eq!(span((2, 9), 0, 4), Some((2, 4)));
        assert_eq!(span((2, 9), 4, 4), Some((0, 4)));
        assert_eq!(span((2, 9), 8, 4), Some((0, 1)));
        assert_eq!(span((2, 9), 12, 4), None); // past the selection
        assert_eq!(span((2, 9), 0, 0), None); // zero-column pane
        // The trailing newline cell of a linewise selection: shown when the row
        // has a column spare, dropped when it would land past the pane edge.
        assert_eq!(span((0, 5), 0, 8), Some((0, 5)));
        assert_eq!(span((0, 5), 0, 4), Some((0, 4)));
        // Never wider than the pane, whatever it is handed.
        for &(s, e) in &[(0usize, 500usize), (0, 5), (7, 9), (100, 200)] {
            if let Some((a, b)) = span((s, e), 0, 30) {
                assert!(b <= 30 && a < b, "{s}..{e} -> {a}..{b}");
            }
        }
    }

    #[test]
    fn viewport_lines_counts_buffer_lines_not_rows() {
        const ROWS: usize = 40;
        let none = || std::iter::empty::<usize>();
        // Truncation: one row each, so the pane's full capacity, file length
        // notwithstanding — unchanged from before wrapping existed.
        assert_eq!(lines_in_rows(std::iter::repeat_n(1, 100), none(), ROWS), ROWS);
        // Wrapped: a line worth several rows crowds the others out.
        assert_eq!(lines_in_rows([10, 10, 10, 10, 1, 1], none(), ROWS), 4);
        // One line taller than the whole pane still counts as one, so scrolling
        // can step over it instead of getting stuck on it.
        assert_eq!(lines_in_rows([100, 1, 1], none(), ROWS), 1);
        assert_eq!(lines_in_rows([100], none(), ROWS), 1);
        // A pane with no room for text advertises no lines: core reads that as
        // zero and clamps, where a lie about one row would scroll by it.
        assert_eq!(lines_in_rows([1, 1], none(), 0), 0);
        assert_eq!(lines_in_rows(none(), none(), 0), 0);
        // Nothing below the view and nothing above it: an empty buffer is zero
        // lines, and core's `len_lines - this` is then 0 either way.
        assert_eq!(lines_in_rows(none(), none(), ROWS), 0);
    }

    /// The end of the file, which is the case core's scroll clamp is built on:
    /// it will not scroll past `len_lines - viewport_lines`, so this number has
    /// to be the count of lines that puts the *last* line on the bottom row.
    #[test]
    fn the_slack_at_the_end_of_a_file_is_filled_by_line_not_by_row() {
        const ROWS: usize = 40;
        // Four lines left below the view, 36 rows spare. Every line one row: the
        // 36 above fill them exactly, so 40 — the pane's capacity, unchanged.
        assert_eq!(
            lines_in_rows([1, 1, 1, 1], std::iter::repeat_n(1, 100), ROWS),
            40
        );
        // The same slack, but the lines above it are four rows each: nine of
        // them fill 36 rows, so the answer is 4 + 9 and *not* 4 + 36.
        //
        // This is the bug. Charging one line per leftover row said 40, core read
        // `len_lines - 40` and scrolled the view up 36 lines — far past the end
        // of the file, taking the last line off the bottom of the window, where
        // it stayed: a full pane reports no slack, so nothing corrected it.
        assert_eq!(
            lines_in_rows([1, 1, 1, 1], std::iter::repeat_n(4, 100), ROWS),
            4 + 9
        );
        // A short file has nothing above to top up with, so it is its own
        // length — and core's `len_lines - this` is 0, which pins it to the top.
        assert_eq!(lines_in_rows([1, 1, 1], std::iter::empty(), ROWS), 3);
        assert_eq!(lines_in_rows([2, 2, 2, 2], std::iter::empty(), ROWS), 4);
    }

    #[test]
    fn a_wrapped_buffer_reports_fewer_lines_than_a_truncated_one() {
        // Four lines: 100 characters, "short", "short", and the empty line the
        // trailing newline leaves behind.
        let buf = Buffer::from_str(&format!("{}\nshort\nshort\n", "x".repeat(100)));
        let mut set = Settings {
            line_numbers: false,
            line_overflow: LineOverflow::Truncate,
            ..Settings::default()
        };
        let ed = Editor::new();
        let m = pane_metrics(&ed, 1);
        // Truncated, every line is one row, so the answer is the pane's height
        // whatever the buffer looks like.
        assert_eq!(visible_lines(m, &buf, 0, 20, 10, &set), 20);
        set.line_overflow = LineOverflow::Wrap;
        // 100 cells in a 10-column pane is 10 rows for the first line alone,
        // then three one-row lines: 13 rows of content and nothing above the
        // view to fill the rest of the pane with, so four lines is the whole
        // answer. Core reads `len_lines - 4` and pins the view to the top,
        // which is where a file shorter than its pane belongs.
        assert_eq!(visible_lines(m, &buf, 0, 20, 10, &set), 4);
        // Scrolled off the top, the seventeen spare rows are filled by walking
        // *back* over the long line — which costs ten rows and buys one line.
        // The old count said 20 here, one line per empty row, and that is the
        // arithmetic that sent the view up past the end of a taller file.
        assert_eq!(visible_lines(m, &buf, 1, 20, 10, &set), 4);
        // Tall enough to matter: the long line alone fills a 5-row pane, and
        // the count must not drop to zero or scrolling stops dead.
        assert_eq!(visible_lines(m, &buf, 0, 5, 10, &set), 1);
        assert_eq!(visible_lines(m, &buf, 0, 0, 10, &set), 0);
        // A pane with no columns must not hang: every line is one row.
        assert_eq!(visible_lines(m, &buf, 0, 5, 0, &set), 4);
    }

    // --- the gutter -------------------------------------------------------

    /// One number per *buffer line*, counted in buffer lines.
    ///
    /// This is the assertion that changed when the gutter stopped counting
    /// screen rows. The old rule numbered every visual row, so a line wrapped
    /// across three of them showed three descending numbers and read as three
    /// lines — and a wrapped line holding the cursor showed its absolute number
    /// on one row and a relative number on the others. See `gutter_number` for
    /// what that bought and why it was not worth it.
    #[test]
    fn relative_line_numbers_count_buffer_lines() {
        // Cursor on line 4. Distances are in lines, whatever any of them are
        // doing on screen.
        let label = |line| gutter_number(line, 4, true);
        assert_eq!((label(1), label(2), label(3)), (3, 2, 1));
        assert_eq!((label(5), label(6)), (1, 2), "and below it too");
        // The cursor's own line keeps the absolute buffer line number, 1-based.
        assert_eq!(gutter_number(4, 4, true), 5);
        // With relative off, every line is absolute.
        assert_eq!(gutter_number(1, 4, false), 2);
        assert_eq!(gutter_number(4, 4, false), 5);
    }

    /// ...and a wrapped line is numbered once, on the row it starts on.
    ///
    /// Asserted through the draw loop's own condition rather than through
    /// `gutter_number`, because "how many numbers does a wrapped line get" is a
    /// question about the loop, and it is the half of this the user actually
    /// sees. `r` is the visual row within the line.
    #[test]
    fn a_wrapped_line_gets_one_number_on_its_first_row() {
        let on = Settings::default();
        let buf = Buffer::from_str("a long line that wraps\n");
        // The draw loop's own condition. `gutter_on` and not `set.line_numbers`,
        // because the buffer gets the last word — see
        // `the_gutter_is_drawn_exactly_when_columns_were_reserved_for_it`.
        let numbered = |r: usize, set: &Settings| gutter_on(&buf, set) && r == 0;
        assert!(numbered(0, &on));
        assert!(!numbered(1, &on), "a continuation row's gutter stays blank");
        assert!(!numbered(2, &on));

        // ...including in relative mode, which is the case that was wrong: this
        // used to be `r == 0 || relative`, so every row got one.
        let rel = Settings { relative_line_numbers: true, ..on.clone() };
        assert!(numbered(0, &rel));
        assert!(!numbered(1, &rel));

        let off = Settings { line_numbers: false, ..on.clone() };
        assert!(!numbered(0, &off));
    }

    /// A click lands on the character under the pointer, through every layout
    /// step between the two: the gutter, the pane's scroll, a tab spread over
    /// several cells, a wide glyph spread over two, and a wrapped line spread
    /// over several rows.
    #[test]
    fn a_click_lands_on_the_character_under_it() {
        // Big enough for eight rows of text plus a modeline.
        let pane = Area { x: 0, y: 0, w: 40 * CW, h: 9 * LH + 2 * PAD };
        let set = Settings::default();
        let buf = Buffer::from_str("alpha\n\tbeta\n漢字 kanji\nomega");
        let win = Window {
            id: 0,
            buffer: buf.id,
            cursor: 0,
            scroll: 0,
            viewport_lines: 8,
            wrap_cols: 0,
            zoom: 100,
        };
        let doc = doc_rect(pane, STATUS, 0);
        let gutter = gutter_w(&buf, &set, CW);
        let ed = Editor::new();
        let m = click_metrics(&ed);
        // The centre of the cell at (row, col), which is where a pointer is.
        let hit = |row: i32, col: i32| {
            let x = doc.x + gutter + col * CW + CW / 2;
            let y = doc.y + row * LH + LH / 2;
            offset_at(m, &buf, &win, &set, pane, STATUS, x, y)
        };

        assert_eq!(hit(0, 0), 0, "first character of the file");
        assert_eq!(hit(0, 3), 3, "'h' of alpha");
        // Past the end of a five-character line: one past the last character,
        // never the newline and never the line below.
        assert_eq!(hit(0, 30), 5);
        // A click in the gutter is column zero of that row, not a negative one.
        assert_eq!(
            offset_at(m, &buf, &win, &set, pane, STATUS, doc.x, doc.y + LH / 2),
            0
        );

        // Line 1 is "\tbeta": the tab is one character occupying `tab_width`
        // cells, so every cell across it answers the tab itself, and 'b' is at
        // the cell after them.
        let line1 = buf.line_start(1);
        assert_eq!(hit(1, 0), line1);
        assert_eq!(hit(1, set.tab_width as i32 - 1), line1, "still the tab");
        assert_eq!(hit(1, set.tab_width as i32), line1 + 1, "'b' of beta");

        // Line 2 is "漢字 kanji": two cells per kanji, and clicking either half
        // of one lands on the character rather than beside it.
        let line2 = buf.line_start(2);
        assert_eq!(hit(2, 0), line2);
        assert_eq!(hit(2, 1), line2, "the right half of 漢 is still 漢");
        assert_eq!(hit(2, 2), line2 + 1, "字");
        assert_eq!(hit(2, 4), line2 + 2, "the space");

        // Scrolling moves what the top row shows, and nothing else.
        let scrolled = Window { scroll: 2, ..win };
        assert_eq!(
            offset_at(m, &buf, &scrolled, &set, pane, STATUS,
                      doc.x + gutter + CW / 2, doc.y + LH / 2),
            line2
        );

        // Below the last line: the end of the buffer, as Emacs does.
        assert_eq!(hit(7, 0), buf.len_chars());
    }

    /// Wrapping is the case the arithmetic is easiest to get wrong: one buffer
    /// line owns several pane rows, so the rows spent before the next line are
    /// not the lines above it.
    #[test]
    fn a_click_on_a_wrapped_line_counts_rows_not_lines() {
        let set = Settings {
            line_overflow: LineOverflow::Wrap,
            line_numbers: false, // no gutter, so a column is a column
            ..Settings::default()
        };
        // Ten columns of text; "0123456789abcdefghij" is exactly two rows.
        let pane = Area { x: 0, y: 0, w: 10 * CW + 2 * PAD, h: 9 * LH + 2 * PAD };
        let buf = Buffer::from_str("0123456789abcdefghij\ntail");
        let win = Window {
            id: 0,
            buffer: buf.id,
            cursor: 0,
            scroll: 0,
            viewport_lines: 8,
            wrap_cols: 10,
            zoom: 100,
        };
        let doc = doc_rect(pane, STATUS, 0);
        let ed = Editor::new();
        let m = click_metrics(&ed);
        let hit = |row: i32, col: i32| {
            offset_at(m, &buf, &win, &set, pane, STATUS,
                      doc.x + col * CW + CW / 2, doc.y + row * LH + LH / 2)
        };

        assert_eq!(hit(0, 0), 0);
        assert_eq!(hit(0, 9), 9, "last cell of the first row");
        assert_eq!(hit(1, 0), 10, "'a' — the continuation row, same buffer line");
        assert_eq!(hit(1, 9), 19);
        // Only *now* does the second buffer line begin, on the third pane row.
        assert_eq!(hit(2, 0), buf.line_start(1));
    }

    /// Word wrap moves a word down whole, so a row can end short of the edge
    /// and the next one starts wherever `wrap_breaks` put it — not at
    /// `row * cols`. Counting it the second way put every click on a
    /// continuation row late by the slack of the rows above it: a word or two.
    #[test]
    fn a_click_on_a_word_wrapped_row_lands_on_the_word_under_it() {
        let set = Settings {
            line_overflow: LineOverflow::Wrap,
            line_numbers: false,
            ..Settings::default()
        };
        let pane = Area { x: 0, y: 0, w: 10 * CW + 2 * PAD, h: 9 * LH + 2 * PAD };
        // "aaaa " fills five of ten cells; "bbbbbb" does not fit in the other
        // five, so it starts the second row.
        let buf = Buffer::from_str("aaaa bbbbbb cc");
        let win = Window {
            id: 0,
            buffer: buf.id,
            cursor: 0,
            scroll: 0,
            viewport_lines: 8,
            wrap_cols: 10,
            zoom: 100,
        };
        let doc = doc_rect(pane, STATUS, 0);
        let ed = Editor::new();
        let m = click_metrics(&ed);
        let hit = |row: i32, col: i32| {
            offset_at(m, &buf, &win, &set, pane, STATUS,
                      doc.x + col * CW + CW / 2, doc.y + row * LH + LH / 2)
        };

        assert_eq!(hit(1, 0), 5, "the first b, where the second row starts");
        assert_eq!(hit(1, 7), 12, "the first c");
        // The empty end of a short row belongs to that row's last character,
        // not to whatever the next row has in that column.
        assert_eq!(hit(0, 8), 4);
    }

    /// The bug: focus a terminal in a split and the org document beside it
    /// stops being centred.
    ///
    /// A measure is drawn per *pane* and there was one in the editor, resolved
    /// by `runtime/modes/modes.lisp` from whichever mode was entered last — so
    /// giving the keyboard to a shell re-resolved it to "no measure" and took
    /// the centring off a pane nobody had touched. The buffer's own measure
    /// wins now, exactly as its own gutter already did.
    #[test]
    fn a_pane_keeps_its_own_measure_when_another_takes_the_keyboard() {
        // What the editor is set to *now*, which is what a terminal claiming no
        // measure leaves behind.
        let set = Settings { text_width: 0, ..Settings::default() };
        let mut org = Buffer::from_str("a paragraph of prose\n");
        org.text_width = Some(20);
        let shell = Buffer::from_str("$ ls\n");

        // The org pane is still measured at 20 columns...
        assert_eq!(measure_px(&org, &set, CW), 20 * CW);
        // ...while the terminal beside it takes the editor's none, which is
        // what a terminal wants: a grid the child owns, full width.
        assert_eq!(measure_px(&shell, &set, CW), 0);

        // And a buffer no mode has spoken for follows the editor, which is the
        // fallback that keeps `(set-text-width n)` in a config meaningful.
        let plain = Buffer::from_str("");
        let wide = Settings { text_width: 80, ..Settings::default() };
        assert_eq!(measure_px(&plain, &wide, CW), 80 * CW);
    }


    /// A centred measure is only worth having if the mouse agrees with it, so
    /// this is the same click test one pane-width to the right: with
    /// `text_width` set, column zero is no longer at the pane's left edge, and
    /// every step between a pixel and a character has to have moved with it.
    ///
    /// The failure this exists to catch is the tempting one — centring by
    /// shifting the glyphs at draw time and leaving the layout alone — which
    /// looks perfect until you click, and then puts point a dozen characters to
    /// the left of the pointer.
    #[test]
    fn a_click_lands_on_the_character_under_it_in_a_centred_measure() {
        // A 60-column pane holding a 20-column measure: 20 columns of margin on
        // each side, which is a large enough offset that an un-inset hit test
        // could not accidentally pass.
        // Truncated, because the right-margin case below is about the marker;
        // the wrapped version of it is `..._on_a_word_wrapped_row_...`.
        let set = Settings {
            line_numbers: false, // no gutter, so a column is a column
            text_width: 20,
            line_overflow: LineOverflow::Truncate,
            ..Settings::default()
        };
        let pane = Area { x: 0, y: 0, w: 60 * CW + 2 * PAD, h: 9 * LH + 2 * PAD };
        //                            0         1         2         3
        //                            0123456789012345678901234567890123
        let buf = Buffer::from_str("alpha beta gamma delta epsilon zeta\nsecond line");
        let win = Window {
            id: 0,
            buffer: buf.id,
            cursor: 0,
            scroll: 0,
            viewport_lines: 8,
            wrap_cols: 20,
            zoom: 100,
        };

        // The buffer has no measure of its own, so it takes the editor's — the
        // fallback half of `measure_px`.
        let doc = doc_rect(pane, STATUS, measure_px(&buf, &set, CW));
        assert_eq!(doc.w, 20 * CW, "the measure is the text column's width");
        assert_eq!(doc.x, PAD + 20 * CW, "...and it is centred in the pane");

        let ed = Editor::new();
        let m = click_metrics(&ed);
        let hit = |col: i32| {
            offset_at(m, &buf, &win, &set, pane, STATUS,
                      doc.x + col * CW + CW / 2, doc.y + LH / 2)
        };
        assert_eq!(hit(0), 0, "the first character, twenty columns in");
        assert_eq!(hit(6), 6, "'b' of beta");
        // Left of the measure is column zero of that row, exactly as a click in
        // the gutter is: the margin is chrome, not text you can point into.
        assert_eq!(
            offset_at(m, &buf, &win, &set, pane, STATUS, pane.x, doc.y + LH / 2),
            0
        );
        // Right of it, the margin is not text: the pointer is clamped to one
        // column past the measure rather than answering the 40th character of a
        // line that is only twenty columns wide on screen. Column 19 carries
        // the truncation marker, so character 20 is exactly what that marker
        // stands for — the first of the tail it is hiding.
        assert_eq!(
            offset_at(m, &buf, &win, &set, pane, STATUS,
                      pane.x + pane.w - 1, doc.y + LH / 2),
            20
        );

        // Turning the measure off moves the *same pixel* twenty columns along
        // the line, which is the proof that the two layouts really do differ
        // and that `doc_rect` is the only thing that made them.
        let full = Settings { text_width: 0, ..set.clone() };
        assert_eq!(
            offset_at(m, &buf, &win, &full, pane, STATUS,
                      doc.x + CW / 2, doc.y + LH / 2),
            20
        );
    }

    /// `consult-line` rows wear the buffer's own colours, taken from the spans
    /// it already has and shifted right by the number in front of them. Nothing
    /// is re-parsed, so this is also the check that the shift is right: an
    /// off-by-`prefix` here would colour the wrong token in the popup.
    #[test]
    fn a_consult_line_row_borrows_the_buffer_s_own_highlight() {
        let mut ed = Editor::new();
        //                             0123456789
        ed.buffer = Buffer::from_str("one\nlet x = 1\nthree");
        // "let" on line 1: chars 4..7 of the buffer.
        ed.buffer.highlights = vec![span(4, 7, HlKind::Keyword), span(12, 13, HlKind::Number)];
        ed.open_prompt(zemacs_core::PromptKind::Line);
        let p = ed.prompt.as_ref().unwrap();

        // Three lines, so "3" plus two spaces.
        assert_eq!(p.prefix, 3);
        let row = p.items[1].clone();
        assert_eq!(row, "2  let x = 1");

        let runs = candidate_runs(&ed, p, 1, &row);
        assert_eq!(
            runs,
            vec![
                (0, 3, HlKind::Comment),  // the number, dimmed like the gutter
                (3, 6, HlKind::Keyword),  // "let", shifted by the prefix
                (11, 12, HlKind::Number), // "1"
            ]
        );
        // ...and the run really does cover "let" in the row as drawn.
        assert_eq!(&row[3..6], "let");
        assert_eq!(&row[11..12], "1");

        // A row whose line is gone (the buffer changed under the prompt) is
        // drawn flat rather than reaching past the end of the rope.
        assert!(candidate_runs(&ed, p, 99, &row).is_empty());
    }

    /// A grep hit is `path:line:text` and has no spans to borrow — the file is
    /// not open. Its structure gets the colour instead, split on the same two
    /// colons the app splits on to open it.
    #[test]
    fn a_grep_row_colours_its_path_and_line_number() {
        let mut ed = Editor::new();
        ed.open_prompt(zemacs_core::PromptKind::Grep);
        let p = ed.prompt.as_ref().unwrap();

        let row = "src/main.rs:42:    let x = 1;";
        assert_eq!(
            candidate_runs(&ed, p, 0, row),
            vec![
                (0, 11, HlKind::Function),   // src/main.rs
                (11, 12, HlKind::Punctuation),
                (12, 14, HlKind::Number),    // 42
                (14, 15, HlKind::Punctuation),
            ]
        );
        assert_eq!(&row[0..11], "src/main.rs");
        assert_eq!(&row[12..14], "42");

        // A row that is not a hit at all — ripgrep printed something else, or
        // the list is still empty — is left alone rather than mis-split.
        assert!(candidate_runs(&ed, p, 0, "no colons here").is_empty());
    }

    #[test]
    fn the_gutter_is_sized_from_the_whole_file() {
        let set = Settings::default();
        let short = Buffer::from_str("a\nb\n");
        let long = Buffer::from_str(&"x\n".repeat(1500));
        // Three digits minimum, so a short file's text does not sit flush left.
        assert_eq!(gutter_digits(&short), 3);
        assert_eq!(gutter_digits(&long), 4);
        assert_eq!(gutter_w(&short, &set, CW), 4 * CW);
        assert_eq!(gutter_w(&long, &set, CW), 5 * CW);
        // Off: the text starts at the document edge and gets those columns back.
        let off = Settings { line_numbers: false, ..set.clone() };
        assert_eq!(gutter_w(&long, &off, CW), 0);
    }

    /// The gutter is a fact about the *buffer*, not about the editor — which is
    /// the whole point, because it is drawn once per pane. Two buffers on screen
    /// at once must be able to disagree, and before this they could not: the
    /// setting was global, so opening prose took the numbers off the source file
    /// beside it and the winner was whichever mode was entered last.
    #[test]
    fn each_buffer_answers_the_gutter_question_for_itself() {
        let set = Settings::default(); // editor-wide: on
        let code = Buffer::from_str("fn main() {}\n");
        let mut prose = Buffer::from_str("Once upon a time\n");
        prose.line_numbers = Some(false);

        assert_eq!(gutter_w(&code, &set, CW), 4 * CW, "code keeps its gutter");
        assert_eq!(gutter_w(&prose, &set, CW), 0, "prose beside it does not");

        // ...and the buffer can dissent the other way too, so turning numbers
        // off globally still leaves a buffer able to ask for them.
        let off = Settings { line_numbers: false, ..set.clone() };
        let mut wants = Buffer::from_str("1\n2\n");
        wants.line_numbers = Some(true);
        assert_eq!(gutter_w(&code, &off, CW), 0);
        assert_eq!(gutter_w(&wants, &off, CW), 4 * CW);

        // A dashboard and a terminal never have one, whatever anybody set:
        // there are no buffer lines to number. Not a policy Lisp has to
        // remember — the renderer knows what those two are.
        for kind in [BufferKind::Dashboard, BufferKind::Terminal] {
            let mut b = Buffer::from_str("x\n");
            b.kind = kind;
            b.line_numbers = Some(true);
            assert_eq!(gutter_w(&b, &set, CW), 0, "{kind:?} shows no gutter");
        }
    }

    /// The gutter's *ink* and the gutter's *columns* are one decision.
    ///
    /// They were two, and on the configuration we ship they disagreed on every
    /// org buffer: `init.lisp` says `(set-line-numbers t)` and
    /// `(set-no-gutter-modes '("org-mode" …))`, so `Buffer::line_numbers` is
    /// `Some(false)` and the width came out zero — while the draw loop asked
    /// `settings.line_numbers`, said yes, and wrote `format!("{n:>3}")` at
    /// `doc.x`, which with no gutter reserved is the first three characters of
    /// the line. Prose with its first three letters overprinted by a number.
    ///
    /// Asserted as the equivalence rather than as a pixel, because the equivalence
    /// is the invariant: whatever decides one has to decide the other.
    #[test]
    fn the_gutter_is_drawn_exactly_when_columns_were_reserved_for_it() {
        let set = Settings::default(); // editor-wide: on, as `init.lisp` sets it
        let mut org = Buffer::from_str("* A heading\nand its prose\n");
        org.major_mode = "org-mode".into();
        org.line_numbers = Some(false); // what `set-no-gutter-modes` parks here

        // The draw loop's condition, and the width, from one answer.
        for buf in [&org, &Buffer::from_str("fn main() {}\n")] {
            assert_eq!(
                gutter_on(buf, &set),
                gutter_w(buf, &set, CW) > 0,
                "ink and columns disagree for {:?}",
                buf.major_mode
            );
        }
        assert!(!gutter_on(&org, &set), "no gutter, so no number over the text");

        // ...and the other three corners of the same matrix, including a buffer
        // dissenting *into* a gutter the editor has turned off.
        let off = Settings { line_numbers: false, ..set.clone() };
        let mut wants = Buffer::from_str("1\n2\n");
        wants.line_numbers = Some(true);
        for (buf, s) in [(&wants, &off), (&wants, &set), (&org, &off)] {
            assert_eq!(gutter_on(buf, s), gutter_w(buf, s, CW) > 0);
        }
        assert!(gutter_on(&wants, &off));

        // A dashboard and a terminal have no lines to number, so neither half
        // fires however loudly anyone asked.
        for kind in [BufferKind::Dashboard, BufferKind::Terminal] {
            let mut b = Buffer::from_str("x\n");
            b.kind = kind;
            b.line_numbers = Some(true);
            assert!(!gutter_on(&b, &set), "{kind:?}");
            assert_eq!(gutter_w(&b, &set, CW), 0, "{kind:?}");
        }
    }

    /// The corner mask has its round side facing out, in all four quadrants.
    ///
    /// `fill_rounded` blits the four quadrants of one disc into the four corners
    /// of a box, and the whole scheme rests on each quadrant already being the
    /// right way round — there is no rotation and no flip on this canvas, so a
    /// mask built wrong cannot be corrected at blit time. It would also upload
    /// and draw without complaint: the result is a panel with four bites out of
    /// it, visible only if somebody happens to be looking at a popup.
    ///
    /// So: for each quadrant, the pixel at the box's *outer* corner must be
    /// clear and the one at its *inner* corner opaque. Four assertions that
    /// between them pin the orientation on both axes.
    #[test]
    fn a_corner_mask_is_round_on_the_outside_of_every_quadrant() {
        let r = PANEL_RADIUS;
        let side = (r * 2) as usize;
        let mask = corner_mask(r);
        let alpha = |x: usize, y: usize| mask[(y * side + x) * 4 + 3];
        let last = side - 1;

        // The four outer corners of the square are the four points furthest from
        // the disc's centre — `r * sqrt(2)` away — so all four are cut.
        for (name, x, y) in [
            ("top-left", 0, 0),
            ("top-right", last, 0),
            ("bottom-left", 0, last),
            ("bottom-right", last, last),
        ] {
            assert_eq!(alpha(x, y), 0, "{name} corner is not cut away");
        }
        // The four pixels around the centre are the innermost of each quadrant
        // and are all fully covered.
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let (x, y) = (r as usize - 1 + dx, r as usize - 1 + dy);
            assert_eq!(alpha(x, y), 255, "the mask is hollow at ({x}, {y})");
        }
        // Symmetric on both axes, which is what makes one disc serve as four
        // corners in the first place.
        for y in 0..side {
            for x in 0..side {
                assert_eq!(alpha(x, y), alpha(last - x, y), "asymmetric across x");
                assert_eq!(alpha(x, y), alpha(x, last - y), "asymmetric across y");
            }
        }
        // Antialiased rather than a staircase: the diagonal from the centre out
        // has to pass through at least one partly covered pixel, or the curve is
        // being drawn with a hard edge and there was no point building a mask.
        assert!(
            (0..side).any(|i| (1..255).contains(&alpha(i, i))),
            "no partial coverage anywhere on the diagonal"
        );
    }

    /// A radius never eats more than half the box.
    ///
    /// The three bands `fill_rounded` paints are the box minus its corner
    /// squares, so a radius past half the shorter side gives the middle band a
    /// negative height and the top and bottom bands a negative width — and makes
    /// the four corner blits overlap in the middle, each one painting its own
    /// antialiased edge over the others. `fill` drops a non-positive rectangle,
    /// so the failure is not a crash but a panel with a translucent seam through
    /// the centre of it.
    #[test]
    fn a_corner_radius_is_clamped_to_half_the_shorter_side() {
        // The clamp as `fill_rounded` spells it.
        let clamp = |radius: i32, w: i32, h: i32| radius.min(w / 2).min(h / 2);

        // Wide enough for the full radius.
        assert_eq!(clamp(PANEL_RADIUS, 200, 80), PANEL_RADIUS);
        // A strip shorter than two radii: the corners meet and stop there.
        assert_eq!(clamp(PANEL_RADIUS, 200, 6), 3);
        assert_eq!(clamp(PANEL_RADIUS, 5, 200), 2);
        // ...and the bands are never negative at the clamped value, which is the
        // property the clamp exists for.
        for (w, h) in [(200, 80), (200, 6), (5, 200), (1, 1), (13, 13)] {
            let r = clamp(PANEL_RADIUS, w, h);
            assert!(h - 2 * r >= 0 && w - 2 * r >= 0, "{w}x{h} r={r}");
        }
    }

    /// A truncated line spends one visual row, whatever an image on it claims —
    /// and the slice the draw loop takes out of its cells stays inside them.
    ///
    /// The failing shape: truncation on, a line a little wider than the pane, and
    /// an overlay image tall enough to want three display rows. `need` is a `max`
    /// over the two claims, so the loop was granted three rows and walked
    /// `wrap_rows` three times — on a line it had already decided to cut at row
    /// zero. Row 1 then sliced `cells[cols .. cols + (cols - 1)]`, because the
    /// truncation marker pins `shown` at `cols - 1` on *every* row, and a line of
    /// `cols + 1` cells has nothing like that much left. An index panic, taking
    /// the frame and the editor with it.
    ///
    /// Asserted through [`drawn_rows`] because that is the function the loop
    /// calls; the arithmetic below it is the loop's, transcribed.
    #[test]
    fn a_truncated_line_stays_one_row_even_under_a_tall_image() {
        let cols = 30usize;
        // One cell past the pane: the narrowest line that both trips the marker
        // and is too short for a second full row.
        let cells = expand_line(&"x".repeat(cols + 1), 4);
        let marker = truncation_marker(cells.len(), cols);
        assert_eq!(marker, Some(cols - 1), "the line is wide enough to be cut");

        // Truncation: one visual row of text, and an image claiming three.
        let (text_rows, tall, image) = (1usize, 1usize, 3usize);
        let need = (text_rows * tall).max(image);
        let rows_left = 8usize;
        let shown_rows = drawn_rows(need.min(rows_left), tall, text_rows);
        assert_eq!(shown_rows, 1, "a truncated line is one row however tall");

        // ...and every row it does walk indexes inside the line. This is the
        // slice that panicked.
        for (rs, re) in rows_of(&cells, cols).into_iter().take(shown_rows) {
            let shown = marker.unwrap_or(re - rs);
            assert!(
                rs + shown <= cells.len(),
                "cells[{rs}..{}] is past {}",
                rs + shown,
                cells.len()
            );
        }

        // The counting twins already believed this, which is why the draw loop
        // disagreeing with them was the bug rather than the feature: one row for
        // the line, whatever is on it.
        let mut buf = Buffer::from_str(&"x".repeat(cols + 1));
        buf.line_numbers = Some(false);
        let ed = Editor::new();
        assert_eq!(line_rows(click_metrics(&ed), &buf, 0, cols as i32 * CW, false, 4), 1);

        // Wrapping is untouched: there the text really does own those rows, and
        // `take` was never the thing bounding them.
        let wrapped = rows_of(&cells, cols).len();
        assert_eq!(wrapped, 2);
        assert_eq!(drawn_rows(wrapped * tall, tall, wrapped), 2);
        // A 2× line still claims two display rows per visual row, and the row
        // budget still cuts it at the bottom of the pane rather than the clamp.
        assert_eq!(drawn_rows(4, 2, wrapped), 2);
        assert_eq!(drawn_rows(1, 2, wrapped), 1, "half a scaled row still draws");
    }

    #[test]
    fn neither_mode_puts_a_cell_outside_its_pane() {
        // A 30-column left pane and a 500-character line, in both modes: every
        // column that gets drawn ends inside the pane, cursor and marker
        // included. This is the bug the whole feature exists for.
        let pane = Area { x: 0, y: 0, w: 2 * PAD + 30 * CW, h: 600 };
        let doc = doc_rect(pane, mh(), 0);
        let right = pane.x + pane.w;
        let cells = expand_line(&"x".repeat(500), 4);

        for &(wrap, cols) in &[(false, 30usize), (true, 30)] {
            let breaks = if wrap { wrap_breaks(&cells, cols) } else { vec![0] };
            let need = breaks.len();
            let marker = (!wrap).then(|| truncation_marker(cells.len(), cols)).flatten();
            for (rs, re) in wrap_rows(&breaks, cells.len()).take(need) {
                let shown = marker.unwrap_or(re - rs);
                assert!(shown <= cols, "wrap={wrap}");
                assert!(doc.x + shown as i32 * CW <= right, "wrap={wrap}");
                if let Some(mc) = marker {
                    assert!(doc.x + (mc as i32 + 1) * CW <= right, "marker spills");
                }
                // The selection of the entire line, clipped to this row.
                let (a, b) = row_span((0, cells.len() + 1), rs, rs + cols).unwrap();
                assert!(doc.x + b as i32 * CW <= right, "selection spills");
                assert!(b > a);
            }
            // The cursor at end of line — the position that used to be drawn at
            // column 500 and left to the clip rect to hide.
            let (_, cc) = cursor_pos(cells.len(), &breaks, cells.len(), cols);
            let x = doc.x + cc as i32 * CW;
            assert!(x <= right, "cursor at {x} outside {pane:?}");
            // `draw_cursor` trims it; a whole cell here would overhang.
            assert!(x + CW.min(right - x) <= right, "trimmed cursor spills");
        }
    }

    #[test]
    fn color_conversion_rounds_and_clamps() {
        assert_eq!(rgb([0.0, 0.0, 0.0]), Color::RGB(0, 0, 0));
        assert_eq!(rgb([1.0, 1.0, 1.0]), Color::RGB(255, 255, 255));
        assert_eq!(rgb([-1.0, 2.0, 0.5]), Color::RGB(0, 255, 128));
    }

    #[test]
    fn mix_interpolates() {
        assert_eq!(mix([0.0; 3], [1.0; 3], 0.0), [0.0; 3]);
        assert_eq!(mix([0.0; 3], [1.0; 3], 1.0), [1.0; 3]);
        assert_eq!(mix([0.0; 3], [1.0; 3], 0.5), [0.5; 3]);
    }

    #[test]
    fn point_size_tracks_dpi() {
        assert_eq!(scale_point_size(18.0, 2.0), 36);
        assert_eq!(scale_point_size(18.0, 1.0), 18);
        assert_eq!(scale_point_size(0.0, 1.0), 4); // clamped, never zero
    }

    // A plausible 1100x760 window at 2x DPI, in the units the popup math uses.
    const LH: i32 = 22;
    const CW: i32 = 11;
    const STATUS: i32 = LH + PAD;

    #[test]
    fn bottom_panel_grows_up_from_the_status_strip() {
        let b = bottom_popup(1100, 760, STATUS, LH, 8);
        assert_eq!(b.rows, 8); // plenty of room, nothing clamped
        assert_eq!(b.x, 0);
        assert_eq!(b.w, 1100); // full bleed, like consult
        assert_eq!(b.h, bottom_chrome_h(LH) + 8 * LH);
        // Bottom edge is exactly the top of the status strip.
        assert_eq!(b.y + b.h, 760 - STATUS);
        // ...and it leaves document visible above.
        assert!(b.y >= LH);
    }

    #[test]
    fn bottom_panel_clamps_instead_of_underflowing_in_a_short_window() {
        // Room for the chrome and about two rows, not the ten asked for.
        let b = bottom_popup(600, STATUS + bottom_chrome_h(LH) + 3 * LH, STATUS, LH, 10);
        assert_eq!(b.rows, 2); // one line held back for the document
        assert_eq!(b.y + b.h, bottom_chrome_h(LH) + 3 * LH);

        // Absurdly short: no rows, still a real rectangle at a sane origin.
        for h in [0, 1, 20, STATUS, STATUS + 5] {
            let b = bottom_popup(600, h, STATUS, LH, 10);
            assert_eq!(b.rows, 0, "h={h}");
            assert!(b.y >= 0 && b.h > 0, "h={h} -> {b:?}");
            assert!(b.h <= (h - STATUS).max(LH), "h={h} -> {b:?}");
        }
    }

    #[test]
    fn bottom_panel_never_asks_for_more_rows_than_requested() {
        // A huge window still honours the caller's cap.
        assert_eq!(bottom_popup(1100, 4000, STATUS, LH, 3).rows, 3);
        assert_eq!(bottom_popup(1100, 4000, STATUS, LH, 0).rows, 0);
    }

    #[test]
    fn center_box_floats_above_the_middle() {
        let b = center_popup(1100, 760, STATUS, LH, CW, 8);
        assert_eq!(b.rows, 8);
        assert_eq!(b.w, 1100 * CENTER_PCT / 100);
        assert_eq!(b.x, (1100 - b.w) / 2); // horizontally centered
        assert_eq!(b.h, center_chrome_h(LH) + 8 * LH);
        // Its centre is above the centre of the document area, and it is fully
        // inside it.
        let avail = 760 - STATUS;
        assert!(b.y + b.h / 2 < avail / 2);
        assert!(b.y > 0 && b.y + b.h <= avail);
    }

    #[test]
    fn center_box_width_is_clamped_at_both_ends() {
        // Narrow window: 66% would be under the minimum, but it must not spill
        // outside the window either.
        let b = center_popup(300, 760, STATUS, LH, CW, 8);
        assert!(b.w <= 300 - 2 * PAD, "{b:?}");
        assert!(b.x >= 0 && b.x + b.w <= 300, "{b:?}");
        // Ultra-wide window: capped in columns, not left to sprawl.
        let b = center_popup(6000, 760, STATUS, LH, CW, 8);
        assert_eq!(b.w, CENTER_MAX_COLS * CW);
        // Degenerate width: still a positive rectangle on screen.
        let b = center_popup(4, 760, STATUS, LH, CW, 8);
        assert!(b.w > 0 && b.x >= 0, "{b:?}");
    }

    #[test]
    fn center_box_clamps_rows_in_a_short_window() {
        let h = STATUS + center_chrome_h(LH) + 4 * LH;
        let b = center_popup(1100, h, STATUS, LH, CW, 10);
        assert_eq!(b.rows, 2); // two document lines held back
        assert_eq!(b.h, center_chrome_h(LH) + 2 * LH);
        assert!(b.y >= 0 && b.y + b.h <= h - STATUS);

        for h in [0, 1, 30, STATUS, STATUS + LH] {
            let b = center_popup(1100, h, STATUS, LH, CW, 10);
            assert_eq!(b.rows, 0, "h={h}");
            assert!(b.y >= 0 && b.h > 0, "h={h} -> {b:?}");
        }
    }

    // --- modeline ---------------------------------------------------------

    /// Enough to compare two shades of the same hue; the bevel only ever pushes
    /// a colour toward white or black, so a channel sum orders them correctly.
    fn luma(c: [f32; 3]) -> f32 {
        c[0] + c[1] + c[2]
    }

    /// A modeline-shaped strip at the bottom of a 1100x760 window.
    const STRIP: Area = Area {
        x: 0,
        y: 726,
        w: 1100,
        h: 34,
    };

    #[test]
    fn positive_relief_lights_the_top_and_left() {
        let edges = bevel(STRIP, 2);
        assert_eq!(
            edges,
            vec![
                (Area { x: 0, y: 726, w: 1100, h: 2 }, true),   // top: lit
                (Area { x: 0, y: 758, w: 1100, h: 2 }, false),  // bottom: shadow
                (Area { x: 0, y: 726, w: 2, h: 34 }, true),     // left: lit
                (Area { x: 1098, y: 726, w: 2, h: 34 }, false), // right: shadow
            ]
        );
        // Every edge is inside the strip it decorates.
        for (e, _) in bevel(STRIP, 2) {
            assert!(e.x >= STRIP.x && e.x + e.w <= STRIP.x + STRIP.w, "{e:?}");
            assert!(e.y >= STRIP.y && e.y + e.h <= STRIP.y + STRIP.h, "{e:?}");
        }
    }

    #[test]
    fn negative_relief_swaps_highlight_and_shadow() {
        let raised = bevel(STRIP, 2);
        let sunken = bevel(STRIP, -2);
        // Same four rectangles...
        let rects = |v: &[(Area, bool)]| v.iter().map(|&(a, _)| a).collect::<Vec<_>>();
        assert_eq!(rects(&raised), rects(&sunken));
        // ...with the light source flipped, which is the entire difference
        // between a raised modeline and a pressed one.
        for (&(_, a), &(_, b)) in raised.iter().zip(&sunken) {
            assert_ne!(a, b);
        }
        assert!(!sunken[0].1 && sunken[1].1); // top shadowed, bottom lit
    }

    #[test]
    fn relief_zero_or_no_room_draws_no_bevel() {
        assert!(bevel(STRIP, 0).is_empty());
        // Degenerate strips: no bevel rather than facing edges overlapping into
        // one solid shadow-coloured bar, and never a negative rectangle.
        for h in [0, 1, 2, 3, 4] {
            for w in [0, 1, 2, 1100] {
                let r = Area { x: 0, y: 0, w, h };
                for relief in [-2, 0, 2] {
                    for (e, _) in bevel(r, relief) {
                        assert!(e.w > 0 && e.h > 0, "w={w} h={h} relief={relief} -> {e:?}");
                        assert!(e.w <= r.w && e.h <= r.h, "w={w} h={h} -> {e:?}");
                    }
                }
            }
        }
        // A 4px strip can hold a 2px box exactly, a 3px one only half of it.
        assert_eq!(bevel_width(Area { x: 0, y: 0, w: 100, h: 4 }, 2), 2);
        assert_eq!(bevel_width(Area { x: 0, y: 0, w: 100, h: 3 }, 2), 1);
    }

    #[test]
    fn bevel_shades_straddle_the_strip_background() {
        // Both directions matter: on a light theme a "lighten" that clipped to
        // white would make the two edges identical and kill the 3D read.
        for background in [[0.06, 0.06, 0.09], [0.98, 0.97, 0.94]] {
            let set = Settings {
                background,
                foreground: [1.0 - background[0]; 3],
                ..Settings::default()
            };
            // The colours are theme-aware now, so they need a whole Editor.
            let mut ed = Editor::new();
            ed.settings = set;

            let base = modeline_bg(&ed, true);
            assert!(luma(highlight_shade(base)) > luma(base), "{background:?}");
            assert!(luma(shadow_shade(base)) < luma(base), "{background:?}");
            // Distinct from the buffer behind it, or the strip has no edge at all.
            assert_ne!(luma(base), luma(background), "{background:?}");
            // The active strip is the brighter and higher-contrast of the two.
            let idle = modeline_bg(&ed, false);
            assert!((luma(base) - luma(background)).abs() > (luma(idle) - luma(background)).abs());
            assert_ne!(luma(modeline_fg(&ed, true)), luma(modeline_fg(&ed, false)));

            // A Lisp `(set-syntax-color "modeline" ...)` overrides the derived
            // shade; leaving it unset is what keeps the strip tracking the theme.
            ed.apply(zemacs_core::EditorCommand::SetSyntaxColor(
                "modeline".into(),
                [0.5, 0.0, 0.0],
            ));
            assert_eq!(modeline_bg(&ed, true), [0.5, 0.0, 0.0]);
            assert_eq!(modeline_bg(&ed, false), idle, "inactive is its own face");
        }
    }

    /// Every row the child is told it has must be one the draw loop will draw.
    ///
    /// The bug this pins: rows came from `pane.h / line_h - 1` — one text row
    /// for the modeline and nothing for its padding, its reliefs or the
    /// document's own `PAD` — while the glyphs were laid out inside `doc_rect`
    /// and dropped at the first row that crossed its bottom edge. So the shell
    /// wrote its prompt onto a row that was never on the screen.
    ///
    /// Asserted against `doc_rect` rather than against a number, because the
    /// number is exactly what must not be written down twice.
    #[test]
    fn every_terminal_row_the_child_is_given_actually_fits() {
        let set = Settings::default();
        // Sizes that are not multiples of the cell, which is where an off-by-one
        // hides: a pane that divides evenly forgives the missing insets.
        for pane in [
            Area { x: 0, y: 0, w: 1100, h: 760 },
            Area { x: 550, y: 100, w: 553, h: 301 },
            Area { x: 0, y: 0, w: 40, h: 30 }, // smaller than one modeline
        ] {
            let (cols, rows) = terminal_grid(CW, LH, &set, pane);
            let doc = doc_rect(pane, modeline_h(LH, &set), 0);

            // The draw loop's own conditions, from `draw_terminal`.
            let last_row_bottom = doc.y + (rows as i32 - 1) * LH + LH;
            let last_col_right = doc.x + (cols as i32 - 1) * CW + CW;
            assert!(
                last_row_bottom <= doc.y + doc.h || rows == 1,
                "row {} of {pane:?} is drawn past the bottom of {doc:?}",
                rows - 1
            );
            assert!(
                last_col_right <= doc.x + doc.w || cols == 1,
                "column {} of {pane:?} is drawn past the right of {doc:?}",
                cols - 1
            );
        }
    }

    /// ...and it must not be short, either — a terminal that gives back rows it
    /// could have drawn is a smaller shell than the pane paid for.
    #[test]
    fn a_terminal_uses_every_row_the_pane_can_hold() {
        let set = Settings::default();
        let pane = Area { x: 0, y: 0, w: 1100, h: 760 };
        let (cols, rows) = terminal_grid(CW, LH, &set, pane);
        let doc = doc_rect(pane, modeline_h(LH, &set), 0);
        assert!(
            doc.y + rows as i32 * LH + LH > doc.y + doc.h,
            "one more row would have fitted"
        );
        assert!(
            doc.x + cols as i32 * CW + CW > doc.x + doc.w,
            "one more column would have fitted"
        );
        // And the old arithmetic really was wrong, so this cannot pass vacuously.
        assert!(
            rows < ((pane.h / LH) - 1) as usize,
            "the pane-height-minus-one-row estimate should be the larger"
        );
    }

    #[test]
    fn modeline_hugs_the_bottom_of_its_window() {
        let set = Settings::default();
        let mh = modeline_h(LH, &set);
        assert!(mh > LH, "the box and padding must add height, not eat the text row");

        let frame = Area { x: 0, y: 0, w: 1100, h: 760 };
        let r = modeline_rect(frame, mh);
        assert_eq!(r, Area { x: 0, y: 760 - mh, w: 1100, h: mh });
        assert_eq!(r.y + r.h, frame.h); // flush with the bottom edge
        // Tall enough for the full relief, by construction.
        assert_eq!(bevel_width(r, relief(&set)), relief(&set).abs());

        // A window that is not the frame — the multi-window case.
        let pane = Area { x: 550, y: 100, w: 550, h: 300 };
        let r = modeline_rect(pane, mh);
        assert_eq!(r, Area { x: 550, y: 400 - mh, w: 550, h: mh });
    }

    #[test]
    fn a_degenerate_window_yields_no_negative_modeline() {
        let mh = modeline_h(LH, &Settings::default());
        for h in [-10, 0, 1, 5, mh - 1, mh, mh + 1] {
            for w in [-4, 0, 1, 1100] {
                let area = Area { x: 3, y: 7, w, h };
                let r = modeline_rect(area, mh);
                assert!(r.w >= 0 && r.h >= 0, "w={w} h={h} -> {r:?}");
                assert!(r.h <= h.max(0), "w={w} h={h} -> {r:?}");
                assert!(r.y >= area.y, "w={w} h={h} -> {r:?}"); // never above its window
                assert_eq!(r.y + r.h, area.y + h.max(0), "w={w} h={h} -> {r:?}");
            }
        }
    }

    #[test]
    fn truncation_counts_chars_not_bytes() {
        // 5 chars, 10 bytes. `&s[..3]` would panic on a codepoint boundary and
        // `s.len() <= cols` would truncate a string that fits.
        assert_eq!(truncate("ααααα", 3), "αα…");
        assert_eq!(truncate("ααααα", 5), "ααααα");
        assert_eq!(truncate("ααααα", 9), "ααααα");
        // Paths and command names, the real payload.
        assert_eq!(truncate("~/Code/zemacs/README.org", 10), "~/Code/ze…");
        assert_eq!(truncate("find-file", 9), "find-file");
        // Degenerate widths must not underflow `n - 1`.
        assert_eq!(truncate("abc", 1), "…");
        assert_eq!(truncate("abc", 0), "");
        assert_eq!(truncate("", 0), "");
    }

    #[test]
    fn box_titles_drop_the_prompt_punctuation() {
        assert_eq!(title_of("M-x "), "M-x");
        assert_eq!(title_of("Find file: "), "Find file");
        assert_eq!(title_of("Buffer: "), "Buffer");
        assert_eq!(title_of(""), "");
    }

    // --- panes ------------------------------------------------------------

    /// The strip a pane reserves with the stock settings: 34px.
    fn mh() -> i32 {
        modeline_h(LH, &Settings::default())
    }

    #[test]
    fn mouse_coordinates_are_scaled_into_drawable_pixels() {
        assert_eq!(scale_point(1.0, 0, 0), (0, 0));
        assert_eq!(scale_point(1.0, 137, 42), (137, 42));
        // Retina: SDL reports the click in window points while every pane
        // rectangle is in drawable pixels. Identity here puts a divider grab in
        // the wrong half of the window.
        assert_eq!(scale_point(2.0, 137, 42), (274, 84));
        assert_eq!(scale_point(2.0, 1, 1), (2, 2));
        // Fractional scales round rather than truncate, so the pixel picked is
        // the one under the pointer.
        assert_eq!(scale_point(1.5, 3, 5), (5, 8));
    }

    #[test]
    fn a_panes_document_stops_above_its_modeline() {
        let pane = Area { x: 550, y: 100, w: 450, h: 300 };
        let doc = doc_rect(pane, mh(), 0);
        let strip = modeline_rect(pane, mh());
        assert!(doc.x >= pane.x && doc.y >= pane.y, "{doc:?} outside {pane:?}");
        assert!(doc.x + doc.w <= pane.x + pane.w, "{doc:?} outside {pane:?}");
        assert!(doc.y + doc.h <= strip.y, "{doc:?} runs into {strip:?}");
        // Every row it advertises fits in what is left.
        let rows = doc_lines(pane, mh(), LH);
        assert_eq!(rows, (doc.h / LH) as usize);
        assert!(doc.y + rows as i32 * LH <= strip.y);
    }

    #[test]
    fn a_pane_too_short_for_a_line_gets_no_lines() {
        for h in [-5, 0, 1, mh(), mh() + PAD, mh() + PAD + LH - 1] {
            let pane = Area { x: 0, y: 0, w: 400, h };
            assert_eq!(doc_lines(pane, mh(), LH), 0, "h={h}");
            let doc = doc_rect(pane, mh(), 0);
            assert!(doc.w >= 0 && doc.h >= 0, "h={h} -> {doc:?}");
        }
        // One pixel more than the chrome plus a line, and one row appears.
        let pane = Area { x: 0, y: 0, w: 400, h: mh() + PAD + LH };
        assert_eq!(doc_lines(pane, mh(), LH), 1);
        assert_eq!(doc_lines(pane, mh(), 0), doc_rect(pane, mh(), 0).h as usize); // no /0
    }

    #[test]
    fn every_pane_pays_for_its_own_modeline() {
        let area = zemacs_core::Rect::new(0, 0, 1000, 600);
        let lines = |p: &zemacs_core::frame::Pane| doc_lines(area_of(p.rect), mh(), LH);

        let f = zemacs_core::Frame::new(0);
        let whole = lines(&f.panes(area)[0]);
        assert!(whole > 0);

        let mut f = zemacs_core::Frame::new(0);
        f.split(zemacs_core::frame::Split::Rows);
        let panes = f.panes(area);
        let (top, bottom) = (lines(&panes[0]), lines(&panes[1]));
        assert!(top > 0 && bottom > 0);
        // Strictly fewer than one window over the same height: two modelines
        // and two divider halves came out of the middle.
        assert!(top + bottom < whole, "{top}+{bottom} vs {whole}");

        // Side by side changes nothing vertically.
        let mut f = zemacs_core::Frame::new(0);
        f.split(zemacs_core::frame::Split::Columns);
        for p in &f.panes(area) {
            assert_eq!(lines(p), whole);
        }
    }

    #[test]
    fn a_long_line_is_cut_at_the_panes_last_whole_column() {
        assert_eq!(visible_cols(30 * CW, CW), 30);
        assert_eq!(visible_cols(30 * CW + CW - 1, CW), 30); // no partial column
        assert_eq!(visible_cols(0, CW), 0);
        assert_eq!(visible_cols(-40, CW), 0); // pane narrower than its gutter
        assert_eq!(visible_cols(100, 0), 100); // never divides by zero

        // The real case: 500 characters in a 30-column left pane. The last cell
        // drawn ends inside the pane, so the right pane keeps its pixels.
        let pane = Area { x: 0, y: 0, w: 2 * PAD + 30 * CW, h: 600 };
        let doc = doc_rect(pane, mh(), 0);
        let cols = visible_cols(doc.w, CW);
        assert_eq!(cols, 30);
        let cells = expand_line(&"x".repeat(500), 4);
        assert!(cells.len() > cols);
        let last = doc.x + (cols as i32 - 1) * CW;
        assert!(last + CW <= pane.x + pane.w, "{last} spills out of {pane:?}");
    }

    #[test]
    fn an_inactive_pane_names_its_own_buffer() {
        let mut ed = Editor::new();
        // The shipped strip is `runtime/init.lisp`'s now, so a test about what a
        // pane says has to say what this one's format is. `%m` is the code that
        // belongs to the *focused* window; `%b` and `%+` belong to whichever
        // buffer the pane is showing.
        ed.modeline.clear();
        ed.modeline
            .push(false, zemacs_core::modeline::Spec::text(" %m "));
        ed.modeline
            .push(false, zemacs_core::modeline::Spec::text("  %b %+"));
        let ed = ed;
        let mut other = Buffer::from_str("");
        other.id = 9;
        other.modified = true;
        other.path = Some(PathBuf::from("/tmp/notes.org"));

        let text = |buf: &Buffer, active: bool| {
            let (left, right) = modeline::segments(&ed, buf, active);
            left.iter()
                .chain(right.iter())
                .map(|s| s.text.clone())
                .collect::<String>()
        };

        let idle = text(&other, false);
        assert!(idle.contains("notes.org") && idle.contains('●'), "{idle}");
        // Nothing about the focused window: the mode, the position and the
        // messages all describe a window this pane is not.
        assert!(!idle.contains(&ed.buffer.name()), "{idle}");
        assert!(!idle.contains("DASHBOARD"), "{idle}");
        // ...and the active pane is the one that names the mode.
        assert!(text(&ed.buffer, true).contains("DASHBOARD"));
    }

    /// Clicking the strip names the segment under the pointer, not the text.
    ///
    /// The three cases that are easy to get wrong and impossible to see: the
    /// boundary between two adjacent segments, the right-hand group being
    /// measured from the far edge, and a pane too narrow to hold that group at
    /// all — where the draw loop drops it whole and so must this.
    #[test]
    fn a_click_on_the_modeline_names_the_segment_it_landed_on() {
        let mut ed = Editor::new();
        ed.modeline.clear();
        ed.modeline.push(false, zemacs_core::modeline::Spec::text(" %m "));
        ed.modeline.push(false, zemacs_core::modeline::Spec::text("  %b"));
        ed.modeline.push(true, zemacs_core::modeline::Spec::text("%l:%c"));
        let ed = ed;

        let (left, right) = modeline::drawn(&ed, &ed.buffer, true);
        // ` DASHBOARD ` is eleven cells, then two spaces and the buffer name.
        let at = |cols, col| modeline_segment_at(&left, &right, cols, col).map(|(t, _)| t);
        assert_eq!(at(80, 0), Some(" %m "));
        assert_eq!(at(80, 10), Some(" %m "));
        // ...and the very next cell belongs to its neighbour, which is the one
        // boundary a fencepost error hides in.
        assert_eq!(at(80, 11), Some("  %b"));

        // The right group is measured from the right edge: `1:1` is three cells,
        // so on an 80-column strip it owns 77, 78 and 79 and nothing before.
        assert_eq!(at(80, 79), Some("%l:%c"));
        assert_eq!(at(80, 77), Some("%l:%c"));
        assert_eq!(at(80, 76), None);

        // A pane with no room for both groups drops the right one whole, so
        // there is nothing over there to click. `saturating_sub` also has to
        // survive it — the left budget goes negative before it is clamped.
        assert_eq!(at(3, 2), None);
        assert_eq!(at(0, 0), None);
    }

    /// A wheel notch is a number of *rows*, and `Editor::scroll` counts lines.
    ///
    /// The gesture that is worst in an org buffer and fine everywhere else: a
    /// paragraph is one buffer line and eight rows on screen, so three notches
    /// of "three lines" threw three paragraphs past you in the one mode that
    /// wraps by default.
    #[test]
    fn a_wheel_notch_crosses_rows_rather_than_lines() {
        // Five lines, the middle one a paragraph wrapped over four rows.
        let heights = [1usize, 1, 4, 1, 1];
        let rows_of = |l: usize| heights[l];

        // From the top, three rows is the first two lines and part of the third
        // — `lines_in_rows` counts the line it lands *in*, so three.
        assert_eq!(scroll_lines_for_rows(rows_of, 0, 5, 3), 3);
        // ...and from the wrapped line itself, three rows is that line alone.
        assert_eq!(scroll_lines_for_rows(rows_of, 2, 5, 3), 1);
        // Backwards, the same: from below it, one notch steps into it and no
        // further.
        assert_eq!(scroll_lines_for_rows(rows_of, 3, 5, -3), -1);
        // ...and from further below, the notch lands *in* the wrapped line
        // rather than stopping short of it. That is the documented ceiling of
        // keeping `scroll` a whole line: a tall line is stepped over or into,
        // never through. Lines 3 and 4 are one row each, so three rows up
        // reaches into line 2 — three lines.
        assert_eq!(scroll_lines_for_rows(rows_of, 5, 5, -3), -3);

        // Never zero in either direction, whatever it is asked. A notch that
        // moved nothing is a dead wheel against a tall line.
        assert_eq!(scroll_lines_for_rows(rows_of, 2, 5, 1), 1);
        assert_eq!(scroll_lines_for_rows(rows_of, 3, 5, -1), -1);
        // ...including at the ends, where there is nothing to count at all. The
        // step is still honest; `Editor::scroll_lines` is what clamps it.
        assert_eq!(scroll_lines_for_rows(rows_of, 0, 5, -3), -1);
        assert_eq!(scroll_lines_for_rows(rows_of, 5, 5, 3), 1);

        // A file with no wrapping and nothing typeset is one row per line, so
        // the conversion is the identity and the wheel feels exactly as it did.
        let plain = |_l: usize| 1usize;
        assert_eq!(scroll_lines_for_rows(plain, 10, 100, 3), 3);
        assert_eq!(scroll_lines_for_rows(plain, 10, 100, -3), -3);
    }

    #[test]
    fn the_divider_is_its_own_shade() {
        for background in [[0.06, 0.06, 0.09], [0.98, 0.97, 0.94]] {
            let mut ed = Editor::new();
            ed.settings = Settings {
                background,
                foreground: [1.0 - background[0]; 3],
                ..Settings::default()
            };
            let d = divider_shade(&ed);
            // Distinct from the buffer it sits between and from both modeline
            // faces, or a split has no visible seam at all.
            assert_ne!(luma(d), luma(background), "{background:?}");
            assert_ne!(luma(d), luma(modeline_bg(&ed, true)), "{background:?}");
            assert_ne!(luma(d), luma(modeline_bg(&ed, false)), "{background:?}");
            // Further from the buffer than either strip, on a light theme too.
            let from_bg = |c: [f32; 3]| (luma(c) - luma(background)).abs();
            assert!(from_bg(d) > from_bg(modeline_bg(&ed, true)), "{background:?}");
        }
    }

    #[test]
    fn a_monospace_font_is_findable() {
        match find_font() {
            Ok(p) => assert!(p.is_file(), "{} does not exist", p.display()),
            // No font on this box is survivable, an unhelpful message is not.
            Err(e) => {
                let msg = e.to_string();
                assert!(msg.contains("ZEMACS_FONT") && msg.contains(FONT_CANDIDATES[0]));
            }
        }
    }

    /// A proportional face is findable, or its absence is the survivable kind.
    ///
    /// Not an assertion that one *is* there: a build box may have none of them,
    /// which is the case [`find_prose_font`] answers `None` for on purpose. What
    /// is asserted is that whatever it answered is real — a path that came back
    /// and is not a file would open as `None` on every face and set a whole
    /// document in the coding font with nothing anywhere saying why.
    #[test]
    fn a_prose_font_is_findable_or_honestly_absent() {
        match find_prose_font() {
            Ok(Some(p)) => assert!(p.is_file(), "{} does not exist", p.display()),
            Ok(None) => {
                // Every candidate really is missing, which is what `None` means.
                for c in PROSE_CANDIDATES {
                    assert!(!PathBuf::from(c).is_file(), "{c} exists but was not found");
                }
            }
            // Only reachable from a bad `$ZEMACS_PROSE_FONT`, and then the
            // message has to name the variable somebody has to go and fix.
            Err(e) => assert!(e.to_string().contains("ZEMACS_PROSE_FONT"), "{e}"),
        }
    }

    /// A scaled face really opens, and really is bigger.
    ///
    /// Everything else about typesetting in this file is arithmetic and is
    /// tested as arithmetic. This is the one step that talks to FreeType, and it
    /// is the step whose failure mode is silent: `open_face` refusing, or the
    /// point size not moving, would draw a heading at body size and no amount of
    /// layout testing would notice.
    ///
    /// No window — `Sdl3TtfContext` needs no video subsystem — so this runs on a
    /// headless box like every other test here. It is the process's own [`ttf`],
    /// initialised by whichever of these tests runs first, which is exactly the
    /// sharing the editor does between two frames.
    #[test]
    fn a_scaled_face_opens_and_is_bigger_than_the_body() {
        let Ok(path) = find_font() else {
            return; // no font on this box; the test above already said so
        };
        let advance = |pct: u16, style: u8| {
            let key = FaceKey {
                point_size: scaled(18, pct).clamp(4, 400) as u16,
                style,
            };
            let face = open_face(&path, key).expect("the body font opens at every step");
            metrics(&face.font)
        };
        let (body_w, body_h) = advance(100, 0);
        for &pct in &SCALE_STEPS[1..] {
            let (w, h) = advance(pct, 0);
            // Bigger in both directions, and roughly by the factor asked for.
            // Roughly, because a point size is rounded to a whole number and a
            // rasteriser rounds again — which is exactly why the *grid* is
            // arithmetic and the face is only a rasteriser. See `draw_run`.
            assert!(w > body_w, "{pct}% is no wider than the body: {w} vs {body_w}");
            assert!(h > body_h, "{pct}% is no taller than the body: {h} vs {body_h}");
            let want = scaled(body_w, pct);
            assert!(
                (w - want).abs() <= 2,
                "{pct}% advance {w} is not within a pixel or two of {want}"
            );
        }
        // Bold and italic open at every size too — the `expect` inside is the
        // assertion, since a style FreeType refused would draw nothing at all.
        //
        // Their advance is deliberately *not* asserted equal to the plain one.
        // It is not: SDL_ttf's synthetic bold smears the outline and gains a
        // pixel on this font, and the italic shears it. That it does not matter
        // is the design — `draw_run` and `draw_weighted` step by the grid's cell
        // and never by the face's advance, so a bold run occupies the columns a
        // plain one would and overhangs its last one by a pixel, exactly as the
        // modeline's bold segments already do.
        for &pct in &SCALE_STEPS {
            for style in 1..4u8 {
                assert!(advance(pct, style).0 > 0, "{pct}%/{style} has no advance");
            }
        }
    }
}

#[cfg(test)]
mod truncate_invariant {
    use super::*;

    /// `draw_segments` subtracts `str_cells(truncate(s, left))` from `left`, so
    /// truncate must never answer something wider than it was asked for. A
    /// `usize` underflow here is a panic in a release-mode editor, not a wrong
    /// pixel — and the modeline is where it bites, because that is the one strip
    /// whose text is arbitrary and whose width runs out.
    #[test]
    fn truncate_never_exceeds_its_budget() {
        let cases = [
            "", "a", "ab", "abc", "…", "……", "漢", "漢字", "漢字漢字",
            "e\u{301}", "e\u{301}e\u{301}e\u{301}", "a\u{301}漢b",
            "very long modeline segment that will certainly not fit",
            "linear-algebra.org", "*tutor-lisp*", "\t\ta", "\u{0}\u{1}a",
            "🙂", "🙂🙂🙂", "a🙂漢e\u{301}…",
        ];
        for s in cases {
            for n in 0..12usize {
                let out = truncate(s, n);
                assert!(
                    str_cells(&out) <= n,
                    "truncate({s:?}, {n}) = {out:?} is {} cells, over budget",
                    str_cells(&out)
                );
            }
        }
    }

    /// The hover box's line breaking, which is the only loop in that surface and
    /// the only part of it that can be wrong without being invisible: a row over
    /// budget draws off the right edge of a box already sized against these
    /// answers.
    #[test]
    fn wrapped_prose_never_exceeds_the_box() {
        let cases = [
            "",
            "short",
            "error: expected `;`, found `}` [probe]",
            // The case the box exists for: one long word, which cannot be broken
            // between and must not be allowed to widen anything.
            "/a/very/long/path/that/is/one/word/with/no/spaces/in/it/at/all.rs",
            "two\nparagraphs\n\nwith a gap",
            "漢字 漢字漢字 a🙂b",
            "   leading and trailing   ",
        ];
        for s in cases {
            for cols in 1..24usize {
                for row in wrap_text(s, cols) {
                    assert!(
                        str_cells(&row) <= cols,
                        "wrap_text({s:?}, {cols}) produced {row:?}, {} cells",
                        str_cells(&row),
                    );
                }
            }
        }
        // Nothing is dropped, and a blank line survives as one — the only
        // vertical punctuation the box has.
        assert_eq!(wrap_text("a b c", 3), ["a b", "c"]);
        assert_eq!(wrap_text("one\n\ntwo", 40), ["one", "", "two"]);
    }

    /// The notice never reaches the modeline, is capped, and gives up rather
    /// than drawing a negative box in a window too short for it.
    #[test]
    fn the_notice_stays_above_the_modeline_and_caps_its_height() {
        let (w, h, status_h, cw, lh) = (1200, 800, 30, 10, 24);
        let b = notice_box(200, 100, w, h, status_h, cw, lh);
        assert_eq!(b.rows, NOTICE_ROWS);
        assert!(b.y + b.h <= h - status_h);
        assert!(b.x + b.w <= w && b.x >= 0);
        assert_eq!(b.w, NOTICE_COLS as i32 * cw + 2 * PAD);
        assert_eq!(notice_box(5, 3, w, h, status_h, cw, lh).rows, 3);
        assert_eq!(notice_box(5, 3, w, 40, status_h, cw, lh).rows, 0);
    }

    /// A short window sheds the logo, the gaps, the banner and the footer, in
    /// that order, before it loses a single menu row — and when even the menu
    /// does not fit, the selection is the row that stays.
    #[test]
    fn a_short_dashboard_drops_decoration_before_the_menu() {
        let item = |selected| Dash::Item {
            key: 'x',
            label: "l".into(),
            hint: String::new(),
            selected,
        };
        let rows = vec![
            Dash::Banner("b1".into()),
            Dash::Banner(String::new()),
            Dash::Banner("b2".into()),
            Dash::Blank,
            Dash::Heading("START"),
            item(false),
            item(false),
            item(true),
            Dash::Blank,
            Dash::Footer("f".into()),
        ];
        let menu = |r: &[Dash]| {
            r.iter().filter(|r| matches!(r, Dash::Item { .. } | Dash::Heading(_))).count()
        };
        // Room for everything: nothing changes.
        assert_eq!(dashboard_fit(rows.clone(), 3, 14), (rows.clone(), 3));
        // Room for the text but not the logo.
        assert_eq!(dashboard_fit(rows.clone(), 3, 10), (rows.clone(), 0));
        // Gaps go (the banner's empty line with them), then the banner, then
        // the footer; the menu is whole each time.
        let (r, _) = dashboard_fit(rows.clone(), 3, 7);
        assert_eq!(r.len(), 7);
        assert_eq!(menu(&r), 4);
        assert_eq!(r.iter().filter(|r| matches!(r, Dash::Banner(_))).count(), 2);
        let (r, _) = dashboard_fit(rows.clone(), 0, 5);
        assert!(r.iter().all(|r| !matches!(r, Dash::Banner(_))) && menu(&r) == 4);
        let (r, _) = dashboard_fit(rows.clone(), 0, 4);
        assert_eq!(r.len(), 4);
        assert_eq!(menu(&r), 4);
        // Two rows: a window that ends on the selection.
        let (r, _) = dashboard_fit(rows, 0, 2);
        assert_eq!(r.len(), 2);
        assert!(matches!(r[1], Dash::Item { selected: true, .. }));
    }
}

/// What can be tested about scenes with no window open.
///
/// Painting cannot: every primitive under `draw_scene` ends at a `WindowCanvas`,
/// and there is no canvas without a window. Measuring almost entirely can, which
/// is the half that matters — it is the arithmetic a document's whole layout
/// hangs off, and its failures are silent rather than loud.
#[cfg(test)]
mod scenes {
    use super::*;
    use zemacs_gui::{Align, Block, Length, Rect as GuiRect};

    /// A style at `size`, in whatever family [`Style::default`] picks — which is
    /// prose, and every test below that says nothing about a family is
    /// deliberately exercising that default rather than working around it.
    fn style(size: u16, bold: bool, italic: bool) -> Style {
        Style {
            size,
            bold,
            italic,
            ..Style::default()
        }
    }

    fn in_family(size: u16, family: Family) -> Style {
        Style {
            size,
            family,
            ..Style::default()
        }
    }

    /// A percentage of the body becomes a point size, and only ever one of the
    /// handful the face cache is bounded by.
    #[test]
    fn a_style_percentage_becomes_a_point_size_off_the_body() {
        let key = |size| face_key(18, scene_cut(style(size, false, false))).point_size;
        assert_eq!(key(100), 18);
        assert_eq!(key(200), 36);
        assert_eq!(key(150), 27);
        // 18 × 125% is 22.5, and a point size is a whole number.
        assert_eq!(key(125), 22);
        // Snapped, not honoured: 140 is nearer 150 than 125, and a face of its
        // own is exactly what `SCALE_STEPS` exists to refuse. 137 lands the
        // other way, which is the point of asserting both — the steps are not
        // evenly spaced and "round it" is not the rule.
        assert_eq!(key(140), key(150));
        assert_eq!(key(137), key(125));
        // A size nobody set. `Style::default` says 100, but the field is a plain
        // `u16` and a builder in Lisp can leave it at nothing.
        assert_eq!(key(0), key(100));
        // Absurd sizes clamp to what SDL_ttf will open rather than wrapping the
        // `u16` on the way through.
        assert_eq!(key(u16::MAX), key(200));
    }

    #[test]
    fn weight_slant_and_family_are_the_three_bits_of_the_face_key() {
        let bits = |b, i, f| {
            face_key(
                18,
                scene_cut(Style {
                    bold: b,
                    italic: i,
                    family: f,
                    ..style(100, false, false)
                }),
            )
            .style
        };
        assert_eq!(bits(false, false, Family::Mono), 0);
        assert_eq!(bits(true, false, Family::Mono), 1);
        assert_eq!(bits(false, true, Family::Mono), 2);
        assert_eq!(bits(true, true, Family::Mono), 3);
        // Bit 2, above both style bits — which is what keeps the two mono faces
        // the renderer holds as *fields* at keys 0 and 1, where `face_font`
        // looks for them.
        assert_eq!(bits(false, false, Family::Prose), 4);
        assert_eq!(bits(true, true, Family::Prose), 7);
        assert!(face_key(18, scene_cut(in_family(100, Family::Prose))).prose());
        assert!(!face_key(18, scene_cut(in_family(100, Family::Mono))).prose());
    }

    /// A family names a *different face*, not a different setting on one.
    ///
    /// The failure this catches is the cheap one: threading `Family` through the
    /// model and the parser and then dropping it before the key, which would
    /// leave every test above passing and every page still set in Menlo.
    #[test]
    fn the_two_families_are_two_faces_at_the_same_size_and_weight() {
        let key = |f| face_key(18, scene_cut(in_family(100, f)));
        let (mono, prose) = (key(Family::Mono), key(Family::Prose));
        assert_ne!(mono, prose, "both families landed on one face key");
        assert_eq!(mono.point_size, prose.point_size, "a family is not a size");
    }

    /// The bound on [`Renderer::faces`] is the one thing a scene could quietly
    /// break, since a scene's sizes are written by hand in Lisp rather than
    /// picked from a list. It cannot: every one of them goes through
    /// [`scene_cut`] first, and the family that multiplies the key space is an
    /// enum of two rather than a name.
    #[test]
    fn no_scene_style_can_name_a_face_outside_the_cache_bound() {
        let mut keys = std::collections::HashSet::new();
        for size in [0u16, 1, 99, 100, 101, 112, 137, 175, 200, 1000, u16::MAX] {
            for bold in [false, true] {
                for italic in [false, true] {
                    for family in [Family::Mono, Family::Prose] {
                        let cut = scene_cut(Style {
                            bold,
                            italic,
                            family,
                            ..style(size, false, false)
                        });
                        assert!(SCALE_STEPS.contains(&cut.pct), "{size}% escaped as {}", cut.pct);
                        keys.insert(face_key(18, cut));
                    }
                }
            }
        }
        assert!(keys.len() <= MAX_FACES, "{} faces, bound is {MAX_FACES}", keys.len());
        // And the bound is what it says it is: four steps, two weights, two
        // slants, two families. Asserting the *number* and not only the
        // inequality is what turns "a family was added and `MAX_FACES` was not"
        // into a failing test rather than a cache that silently clears itself
        // every few frames.
        assert_eq!(MAX_FACES, 32);
        assert_eq!(keys.len(), MAX_FACES, "the whole key space should be reachable");
    }

    /// A face the cache would not open degrades to the body metric.
    ///
    /// `None` is exactly what [`Renderer::face_font`] answers for a face
    /// [`open_face`] refused — a font file that will not load at that point
    /// size — and the failure this guards is the quiet one: a zero advance wraps
    /// every word of a paragraph onto one line and stacks a whole document at
    /// one point, which reads as a layout bug and not as a missing font.
    #[test]
    fn a_size_the_face_cache_refuses_measures_on_the_body_metric_instead_of_zero() {
        // Four characters at a 10-pixel cell, doubled.
        assert_eq!(advance_in(None, 10, "abcd", 200), 80);
        assert_eq!(advance_in(None, 10, "abcd", 100), 40);
        // A wide character is two cells here exactly as it is on the grid.
        assert_eq!(advance_in(None, 10, "漢", 100), 20);
        // Nothing to set is nothing wide, which is not the same failure.
        assert_eq!(advance_in(None, 10, "", 100), 0);
        // Never zero for text that exists, even where the arithmetic would
        // round to it — `scaled` has a one-pixel floor for this reason.
        assert!(advance_in(None, 0, "a", 100) > 0);
        assert_eq!(line_in(None, 20, 16, 150), (30, 24));
        assert_eq!(line_in(None, 20, 16, 100), (20, 16));
    }

    /// The real path, with a real font and no window — `Sdl3TtfContext` needs no
    /// video subsystem, which is what lets this run on a headless box, and
    /// [`ttf`] is one for the whole test binary the way it is one per editor.
    #[test]
    fn a_real_face_measures_a_string_wider_than_nothing_and_larger_sizes_wider_still() {
        let Ok(path) = find_font() else {
            return; // no font on this box; `a_monospace_font_is_findable` says so
        };
        let open = |pct: u16| {
            open_face(&path, face_key(18, scene_cut(style(pct, false, false))))
                .expect("the body font opens at every step")
        };
        let (body, big) = (open(100), open(200));
        let (bw, bh) = (
            advance_in(Some(&body.font), 0, "measure", 100),
            line_in(Some(&body.font), 0, 0, 100),
        );
        assert!(bw > 0, "a real face measured 'measure' as nothing");
        assert!(bh.0 > 0 && bh.1 > 0, "a real face has no line box: {bh:?}");
        // The fallback's `cell_w` and `line_h` are passed as zero above on
        // purpose: if the real face were being ignored those calls would answer
        // the one-pixel floor, and the assertions above would have caught it.
        let (gw, gh) = (
            advance_in(Some(&big.font), 0, "measure", 200),
            line_in(Some(&big.font), 0, 0, 200),
        );
        assert!(gw > bw, "200% measured {gw}, no wider than the body's {bw}");
        assert!(gh.0 > bh.0, "200% is no taller than the body: {gh:?} vs {bh:?}");
        // An empty string is nothing wide in a real face too, which is what
        // lets a paragraph hold an empty run without reserving a pixel for it.
        assert_eq!(advance_in(Some(&body.font), 8, "", 100), 0);
    }

    /// A box with no proportional font sets its prose in the coding face, and
    /// the fold happens to the *key* so that nothing is opened twice.
    ///
    /// The failure this guards is the one the whole scheme is exposed to:
    /// `Family::Prose` on a machine that has none of [`PROSE_CANDIDATES`]. The
    /// wrong answers are a face that opens as `None` and measures at the grid's
    /// arithmetic while everything around it measures in a real font, and a
    /// second key holding a second copy of the monospace file. Both are avoided
    /// by the prose bit simply not surviving [`on_this_box`].
    /// The picker's list, which is only useful if it is both *complete* enough
    /// to contain the font you want and *narrow* enough not to bury it.
    ///
    /// Asserted against the box rather than against a fixture, because the thing
    /// that can break is the scan: a directory list that misses the user's own
    /// `~/Library/Fonts`, or an extension filter that drops `.ttc` and so drops
    /// Menlo. Every machine this runs on has a monospace font — `find_font`
    /// treats not having one as fatal — so "at least one" is a real floor and
    /// not a tautology.
    #[test]
    fn the_font_scan_finds_monospace_faces_and_only_those() {
        let fonts = monospace_fonts();
        assert!(!fonts.is_empty(), "no monospace font found anywhere on this box");
        for (family, path) in &fonts {
            assert!(!family.is_empty(), "{path:?} came back with no family name");
            assert!(path.is_file(), "{path:?} is not a file");
        }
        // Sorted and deduplicated, since it is drawn as a list and scrolled.
        let names: Vec<String> = fonts.iter().map(|(n, _)| n.to_lowercase()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(names, sorted, "the list is shown as-is: {names:?}");
        // ...and it really is filtered. A full macOS carries several hundred
        // faces and only a few dozen of them are monospace; a scan that had
        // stopped testing `face_is_fixed_width` would return everything.
        assert!(
            fonts.len() < 200,
            "{} fonts is the whole font book, not the monospace ones",
            fonts.len()
        );
    }

    #[test]
    fn a_prose_face_with_no_font_behind_it_becomes_the_mono_face_and_not_nothing() {
        let mono = face_key(18, scene_cut(in_family(100, Family::Mono)));
        let prose = face_key(18, scene_cut(in_family(100, Family::Prose)));
        let elsewhere = PathBuf::from("/System/Library/Fonts/NoSuchProseFont.ttf");

        // With a proportional font, the two stay two.
        assert_eq!(on_this_box(prose, Some(&elsewhere)), prose);
        assert_eq!(on_this_box(mono, Some(&elsewhere)), mono);
        // Without one, prose *is* mono — the same key, so the same single entry
        // in the cache and the same `self.font` behind it.
        assert_eq!(on_this_box(prose, None), mono);
        assert_eq!(on_this_box(mono, None), mono);
        // And the size and weight survive the fold: it degrades the family and
        // nothing else, so a 200% bold heading is still a 200% bold heading.
        let big = face_key(18, scene_cut(Style { bold: true, ..in_family(200, Family::Prose) }));
        let folded = on_this_box(big, None);
        assert_eq!(folded.point_size, big.point_size);
        assert_eq!(folded.style, 1, "bold, mono, and nothing else");

        // The path follows the same rule one level down, for a key built by
        // hand rather than through `Renderer::cut_key`.
        let m = PathBuf::from("/mono.ttf");
        assert_eq!(face_file(prose, &m, None), m.as_path());
        assert_eq!(face_file(prose, &m, Some(&elsewhere)), elsewhere.as_path());
        assert_eq!(face_file(mono, &m, Some(&elsewhere)), m.as_path());
    }

    /// The two families really are two different files, and the prose one really
    /// is proportional.
    ///
    /// Everything else about a family here is arithmetic on a bit. This is the
    /// step that talks to FreeType, and its failure is the silent one: a prose
    /// candidate that will not open answers `None`, and a page then draws in the
    /// coding font with the whole plumbing above it working perfectly.
    #[test]
    fn the_prose_face_opens_and_sets_the_same_words_unlike_the_mono_one() {
        let (Ok(mono_path), Ok(Some(prose_path))) = (find_font(), find_prose_font()) else {
            return; // the two tests above have already said which is missing
        };
        let open = |path: &PathBuf, family| {
            open_face(path, face_key(18, scene_cut(in_family(100, family))))
                .unwrap_or_else(|e| panic!("{} at the body size: {e}", path.display()))
        };
        let mono = open(&mono_path, Family::Mono);
        let prose = open(&prose_path, Family::Prose);

        // Proportional means an `i` is narrower than an `m`. On the grid they
        // are the same width by definition, which is what makes this the one
        // assertion that cannot pass by accident on the mono face.
        let w = |f: &Face, s: &str| advance_in(Some(&f.font), 0, s, 100);
        assert_eq!(w(&mono, "i"), w(&mono, "m"), "the coding font is not monospace");
        assert!(
            w(&prose, "i") < w(&prose, "m"),
            "{} sets i and m the same width — it is not a proportional face",
            prose_path.display()
        );
        // And a paragraph of it is narrower than the same words on the grid,
        // which is the visible half of why a page is set in it at all.
        let s = "The dimensions of a linear map satisfy a rank-nullity relation.";
        assert!(
            w(&prose, s) < w(&mono, s),
            "prose set {} wide against the grid's {}",
            w(&prose, s),
            w(&mono, s)
        );
    }

    /// **What a run measures is exactly where the pen lands, and exactly how
    /// wide the ink is** — checked in the face where it is hardest to be true.
    ///
    /// Three facts, and together they are the whole agreement:
    ///
    /// 1. [`advance_in`] is the sum of its characters' widths, taken from the
    ///    font one character at a time. Asserted against the raw `size_of` calls
    ///    rather than against itself, so rewriting it in terms of a whole string
    ///    fails here rather than on somebody's screen.
    /// 2. `draw_text_frame` steps the pen by that same per-character number.
    ///    That one is not testable without a canvas; it is one line, and it is
    ///    the line this test exists to protect.
    /// 3. The *texture* blitted for a character is precisely that many pixels
    ///    wide, since `glyph_texture` renders it as a one-character string and
    ///    that is what `size_of` measures. So a character's ink cannot leave the
    ///    cell the pen reserved for it, and a piece's ink cannot leave the piece.
    ///
    /// Which is why the interesting comparison is *not* against the face's own
    /// measurement of the whole string. That number differs in both directions —
    /// narrower where a kern pair pulls `AV` together, wider where the final
    /// glyph's ink overhangs its advance — and the renderer never asks for it.
    /// The last time measuring and drawing disagreed, the cause was exactly
    /// that: a whole-string `size_of` against a per-character draw, which
    /// rendered an italic run's neighbour as `sidesrather`.
    #[test]
    fn a_prose_run_measures_the_pixels_its_glyphs_will_actually_cover() {
        let Ok(Some(path)) = find_prose_font() else {
            return; // no proportional font on this box
        };
        // Every cut a document actually uses, since a sheared italic is where
        // the bearings are worst.
        for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
            let cut = scene_cut(Style { bold, italic, ..in_family(100, Family::Prose) });
            let face = open_face(&path, face_key(18, cut)).expect("the prose face opens");
            let font = &face.font;
            // Pairs a designer would have kerned, an ascender-descender clash,
            // and text with punctuation and accents in it.
            let mut ever_differed = false;
            for s in ["AV", "To", "Way", "Yo.", "rank-nullity", "naïve — café", "f) (g"] {
                let mut per_char = 0;
                for c in s.chars() {
                    let mut buf = [0u8; 4];
                    let t = c.encode_utf8(&mut buf);
                    let step = font.size_of(t).map_or(0, |(w, _)| w as i32);
                    // The ink of this character is this wide, so stepping the pen
                    // by it leaves the next character clear of it. A space has no
                    // ink and is skipped by the painter, which is why it is the
                    // one character not asserted about.
                    if c != ' ' {
                        let ink = font
                            .render(t)
                            .blended(Color::RGB(255, 255, 255))
                            .expect("the prose face rasterises its own characters");
                        assert_eq!(
                            ink.width() as i32,
                            step,
                            "{c:?} is {} pixels of ink in a {step}-pixel step",
                            ink.width()
                        );
                    }
                    per_char += step;
                }
                assert_eq!(
                    advance_in(Some(font), 0, s, 100),
                    per_char,
                    "{s:?} is not measured as the sum of its characters"
                );
                // And the distinction is a real one in this face rather than a
                // rule about nothing: somewhere in this list the whole string
                // measures differently from its own characters summed.
                ever_differed |= font.size_of(s).map_or(0, |(w, _)| w as i32) != per_char;
            }
            assert!(
                ever_differed,
                "no string measured differently whole — is this face really proportional?"
            );
        }
    }

    /// The glyphs the modes actually draw a page's furniture out of. Every one
    /// of them was chosen by `org-modern.lisp` and `math.lisp` for being in both
    /// `SFNSMono` and `Menlo`, because the *grid* had this same bug first and
    /// those tables are the workaround — which is precisely what makes them the
    /// right characters to test the substitution with: the coding face is
    /// guaranteed to carry them, so a substitution into it buys a real glyph
    /// rather than one `.notdef` for another.
    ///
    /// Not `☐`, `☑` or `◉`, which is the trap. They are what Emacs draws and what
    /// the bug report says, and no font this renderer opens on a current macOS
    /// has any of them — a test written against those asserts a thing the fix
    /// cannot deliver, and the fix is not the one at fault.
    const PAGE_FURNITURE: &[char] = &['□', '✓', '✗', '●', '○', '■', '▸', '‣', '→'];

    /// A character the prose face has no glyph for is set in the coding face of
    /// the same cut, and one it *has* is left alone.
    ///
    /// The defect: a curriculum's checkboxes came out as `▯▯ 0/2` and a heading's
    /// bullet as another hollow box, because Charter maps none of them and a face
    /// with no glyph draws `.notdef`. The two wrong fixes this pins down are a
    /// substitution that never fires — the page still full of tofu — and one that
    /// fires for everything, which sets the whole of a serif page in the coding
    /// font and would satisfy every assertion about the symbols on its own.
    #[test]
    fn a_symbol_the_prose_face_has_no_glyph_for_is_set_in_the_mono_face_of_the_same_cut() {
        let (Ok(mono_path), Ok(Some(prose_path))) = (find_font(), find_prose_font()) else {
            return; // the two font tests have already said which is missing
        };
        // Every cut, because a substitution changes the family and must change
        // nothing else: a 200% bold heading's star is still 200% and still bold.
        for (pct, bold, italic) in [(100, false, false), (200, true, false), (100, false, true)] {
            let cut = scene_cut(Style { bold, italic, ..in_family(pct, Family::Prose) });
            let key = face_key(18, cut);
            let prose = open_face(&prose_path, key).expect("the prose face opens");
            let at = |c| substituted(key, |_| Some(&prose.font), c);

            // Nothing anywhere maps the private use area, so this is the leg that
            // holds whichever proportional face the box happened to have.
            let sub = at('\u{e123}');
            assert_eq!(sub, key.mono(), "an unmapped character stayed in the prose face");
            assert_eq!(sub.point_size, key.point_size, "a substitution resized the glyph");
            assert_eq!(sub.style, key.style & 3, "a substitution changed more than the family");
            assert!(!sub.prose());

            // And the characters that actually produced the screenshot. A prose
            // face carrying one of these is not the face that produced the bug,
            // and there is nothing for this to say about it.
            let mono = open_face(&mono_path, key.mono()).expect("the coding face opens");
            let mut ever_substituted = false;
            for &c in PAGE_FURNITURE {
                if prose.font.find_glyph(c).is_none() {
                    ever_substituted = true;
                    assert_eq!(at(c), key.mono(), "{c:?} was left in a face that cannot set it");
                    assert!(
                        mono.font.find_glyph(c).is_some(),
                        "{} cannot set {c:?} either — substituting into it buys nothing",
                        mono_path.display()
                    );
                }
            }
            assert!(
                ever_substituted,
                "{} carries every one of a page's symbols — this box cannot see the bug",
                prose_path.display()
            );

            // A letter every text face has stays in the face the run named.
            assert!(prose.font.find_glyph('é').is_some(), "a text face with no é");
            assert_eq!(at('é'), key, "a character the prose face has was substituted away");
        }
    }

    /// **The face that measures a character is the face that draws it**, because
    /// there is one answer and both take theirs from it.
    ///
    /// Asserted against [`substituted`] rather than against a second copy of the
    /// rule, which is the only version of this that could ever fail: a test that
    /// re-derived "which face is this" would agree with itself while the renderer
    /// disagreed with the screen. That is the failure [`Renderer::body_face`]
    /// documents — a family added to the painter and not the measure, which set a
    /// page in the wrong font and spaced it in the right one — and a per-character
    /// substitution is the same hazard at a finer grain.
    ///
    /// So everything below is derived from one call: the file the painter opens,
    /// the font the measure asks, and the ink SDL_ttf actually blits.
    #[test]
    fn the_face_that_measures_a_character_is_the_face_that_draws_it() {
        let (Ok(mono_path), Ok(Some(prose_path))) = (find_font(), find_prose_font()) else {
            return;
        };
        let key = face_key(18, scene_cut(in_family(100, Family::Prose)));
        let prose = open_face(&prose_path, key).expect("the prose face opens");
        let mono = open_face(&mono_path, key.mono()).expect("the coding face opens");

        let every: Vec<char> = ['a', 'é', '—', '\u{e123}']
            .into_iter()
            .chain(PAGE_FURNITURE.iter().copied())
            .collect();
        for c in every {
            let face = substituted(key, |_| Some(&prose.font), c);
            let (font, file) = if face == key {
                (&prose.font, &prose_path)
            } else {
                (&mono.font, &mono_path)
            };

            // The painter opens `face` from this file...
            assert_eq!(
                face_file(face, &mono_path, Some(&prose_path)),
                file.as_path(),
                "{c:?} is drawn out of a different file than it is measured in"
            );
            // ...the pen steps by that same font's advance for the character...
            let mut buf = [0u8; 4];
            let t = c.encode_utf8(&mut buf);
            let step = advance_in(Some(font), 0, t, 100);
            // ...and that is exactly the ink the blit puts down, so a substituted
            // glyph cannot overhang the space the measure reserved for it.
            let ink = font
                .render(t)
                .blended(Color::RGB(255, 255, 255))
                .expect("the resolved face rasterises the character it was chosen for");
            assert_eq!(ink.width() as i32, step, "{c:?} is {} of ink in a {step} step", ink.width());
        }
    }

    /// The gate on the hot path: ASCII never reaches the glyph lookup.
    ///
    /// Two claims, and the second is the one worth a test. The answer is the face
    /// the run named — but it is reached *without the font being found at all*,
    /// which is the hash lookup and the C call this is here to save on every
    /// visible character of every frame. The closure below records being asked,
    /// so a rewrite that resolves first and gates afterwards fails here rather
    /// than in a profile nobody takes.
    #[test]
    fn no_ascii_character_ever_leaves_the_face_its_run_named() {
        let key = face_key(18, scene_cut(in_family(100, Family::Prose)));
        let asked = std::cell::Cell::new(false);
        let never = |_| {
            asked.set(true);
            None::<&Font<'static>>
        };
        for c in (0u8..=127).map(char::from) {
            assert_eq!(substituted(key, never, c), key, "{c:?} was substituted");
        }
        assert!(!asked.get(), "an ASCII character reached the glyph lookup");

        // A mono run is the other free case, and for every character rather than
        // only the ASCII ones: there is no other family to substitute *to*.
        let mono = key.mono();
        for &c in PAGE_FURNITURE.iter().chain(&['\u{e123}', 'é']) {
            assert_eq!(substituted(mono, never, c), mono, "{c:?} left the coding face");
        }
        assert!(!asked.get(), "a run already in the coding face reached the glyph lookup");
    }

    /// What makes the gate above sound: the face this box actually found covers
    /// every printable ASCII character, so skipping the lookup for them cannot
    /// hide a missing glyph.
    ///
    /// It is a property of [`PROSE_CANDIDATES`] and not of ASCII. A display face,
    /// an icon face or a subsetted webfont added to that list fails here, which is
    /// the signal to delete the gate rather than widen it.
    #[test]
    fn the_prose_face_covers_every_printable_ascii_character() {
        let Ok(Some(path)) = find_prose_font() else {
            return;
        };
        let key = face_key(18, scene_cut(in_family(100, Family::Prose)));
        let face = open_face(&path, key).expect("the prose face opens");
        for c in (0x20u8..=0x7e).map(char::from) {
            assert!(
                face.font.find_glyph(c).is_some(),
                "{} has no glyph for {c:?}, so the ASCII gate in `substituted` hides a tofu",
                path.display()
            );
        }
    }

    /// The icons Claude Code draws its interface out of, in the built-in
    /// terminal, in whatever font the editor is set in.
    ///
    /// This is the bug named on [`SYMBOL_CANDIDATES`], asserted from both ends.
    /// The coding face has none of these — that is the first assertion, and it
    /// is what makes the rest of the test mean anything — so before there was a
    /// chain to fall through to, [`Renderer::draw_glyph_in`] blitted whatever
    /// SDL_ttf handed back for a glyph the font does not have, which is a tofu
    /// box. An empty chain is exactly that state, and it is the second
    /// assertion: delete [`SYMBOL_CANDIDATES`] and the third one fails.
    ///
    /// Every character here is one this editor is asked to draw sixty times a
    /// second while an agent is running in a pane, and not one of them is in the
    /// Private Use Area — which is why choosing a Nerd Font never helped. A Nerd
    /// Font patch adds the PUA and leaves Miscellaneous Technical and Dingbats
    /// exactly as it found them.
    #[test]
    fn the_icons_a_terminal_agent_draws_are_found_outside_the_coding_font() {
        const ICONS: &[char] = &[
            '\u{23fa}', // ⏺ the bullet on a tool call
            '\u{23bf}', // ⎿ the elbow under its result
            '\u{2610}', // ☐ a todo
            '\u{2612}', // ☒ a finished one
            '\u{29c9}', // ⧉
            '\u{23f5}', // ⏵
            '\u{273b}', // ✻ the spinner, and the three frames after it
            '\u{273d}', // ✽
            '\u{2722}', // ✢
            '\u{2733}', // ✳
        ];
        let paths = find_symbol_fonts();
        // Not `if paths.is_empty() { return }`, which is how this test would
        // pass by not running — including on the machine the bug was reported
        // from, and including with the fix taken back out. Every macOS entry in
        // [`SYMBOL_CANDIDATES`] ships with the OS, so an empty chain there is a
        // stale list, which is this same bug arriving by a different door.
        // Elsewhere the list is a best guess at a desktop install and a box
        // without those two files has genuinely nothing to be checked against.
        if cfg!(target_os = "macos") {
            assert!(!paths.is_empty(), "macOS has all of {SYMBOL_CANDIDATES:?}");
        } else if paths.is_empty() {
            return;
        }
        let font = find_font().expect("a monospace font, or nothing draws at all");
        let coding = open_face(&font, FaceKey::body(18, false)).expect("the body face opens");
        let mut cache = HashMap::new();

        for &c in ICONS {
            // The premise. If a coding font ever does grow these, this line is
            // the one that says so — and the fallback below becomes dead weight
            // rather than the only reason the character is on screen.
            assert!(
                coding.font.find_glyph(c).is_none(),
                "{} has U+{:04X} after all; the fallback below is no longer what draws it",
                font.display(),
                c as u32
            );
            // With no chain — which is what this renderer had — there is nowhere
            // else to look, and the cell is a tofu.
            assert!(
                symbol_face(&mut cache, &[], 18, c).is_none(),
                "an empty chain answered for U+{:04X}",
                c as u32
            );
            assert!(
                symbol_face(&mut cache, &paths, 18, c).is_some(),
                "nothing in {paths:?} has U+{:04X}, so it still draws as a tofu",
                c as u32
            );
        }
    }

    /// A substitution **reuses** a face key rather than minting one, so the
    /// bound on [`Renderer::faces`] survives it.
    ///
    /// The failure it prevents is the quiet one that [`MAX_FACES`] exists for: a
    /// fallback that built a key of its own — a third family bit, a nudged point
    /// size — would push the live set past a cap sized for the closed space, and
    /// [`cached_face`] would answer by emptying the whole cache and
    /// re-rasterising the screen, every few frames, forever.
    #[test]
    fn a_substitution_reuses_a_face_key_the_cache_bound_already_counted() {
        let mut keys = std::collections::HashSet::new();
        for &pct in &SCALE_STEPS {
            for bold in [false, true] {
                for italic in [false, true] {
                    for family in [Family::Mono, Family::Prose] {
                        let cut = scene_cut(Style {
                            bold,
                            italic,
                            family,
                            ..style(pct, false, false)
                        });
                        keys.insert(face_key(18, cut));
                    }
                }
            }
        }
        assert_eq!(keys.len(), MAX_FACES, "the closed key space is not what it was");
        for k in &keys {
            assert!(
                keys.contains(&k.mono()),
                "substituting out of {k:?} names a face outside the bound"
            );
            // And it is the same cut but for the family, which is what makes it a
            // key that was already counted rather than one that happens to fit.
            assert_eq!(k.mono().point_size, k.point_size);
            assert_eq!(k.mono().style, k.style & 3);
            assert!(!k.mono().prose());
        }
    }

    /// Eight pixels a character, sixteen a line — the fake metric every wrapping
    /// test in `crates/gui` is written against.
    struct Eight;

    impl Measure for Eight {
        fn advance(&self, text: &str, _style: Style) -> i32 {
            text.chars().count() as i32 * 8
        }
        fn line(&self, _style: Style) -> (i32, i32) {
            (16, 12)
        }
    }

    /// `Piece::start` and `Piece::end` are byte offsets into a run's string, and
    /// `draw_text_frame` slices with them.
    ///
    /// The doc comment on `Piece` promises they are always on character
    /// boundaries, and the painter's `text.get(..)` is written not to trust it —
    /// but a promise nothing checks is a promise that quietly stops being true.
    /// This is the check, at the widths where it would break: one pixel, where
    /// every word overflows and `wrap` falls into its per-character path, and a
    /// few just wide enough to break in the middle of a multi-byte word.
    #[test]
    fn every_piece_of_a_wrapped_paragraph_starts_and_ends_on_a_character_boundary() {
        let runs = vec![
            Run::Text {
                text: "漢字 café — naïve 🙂🙂 x".into(),
                style: style(100, false, false),
                tag: None,
            },
            Run::Text {
                text: "e\u{301}e\u{301}e\u{301}".into(),
                style: style(200, true, false),
                tag: None,
            },
        ];
        let mut scene = Scene::default();
        let text = scene.push(Node::Text {
            runs: runs.clone(),
            align: Align::Start,
        });
        let root = scene.push(Node::Block(Block {
            children: vec![text],
            width: Length::Fill,
            ..Block::default()
        }));
        scene.set_root(root);

        for w in [1, 7, 8, 9, 16, 41, 400] {
            let laid = zemacs_gui::layout(
                &scene,
                GuiRect {
                    x: 0,
                    y: 0,
                    w,
                    h: 4000,
                },
                &Eight,
            );
            for f in &laid.frames {
                for line in &f.lines {
                    for p in &line.pieces {
                        let Some(Run::Text { text, .. }) = runs.get(p.run) else {
                            continue;
                        };
                        assert!(
                            text.get(p.start..p.end).is_some(),
                            "at width {w}, piece {}..{} does not slice {text:?}",
                            p.start,
                            p.end
                        );
                    }
                }
            }
        }
    }
}


#[cfg(test)]
mod window_zoom {
    use super::*;

    // The same body metrics `tests` uses, redeclared because they are private
    // to that module and this one is a sibling.
    const LH: i32 = 22;
    const CW: i32 = 11;
    const STATUS: i32 = LH + PAD;

    /// A zoomed pane measures in its own cell and its own row.
    ///
    /// The arithmetic the draw loop and the click map share, asserted on the
    /// shared half: `scaled` is what turns the editor's body size into this
    /// window's, and it is the identity at 100 — which is the claim that every
    /// unzoomed pane is byte-for-byte what it was.
    #[test]
    fn a_windows_units_are_its_body_size_times_its_zoom() {
        assert_eq!((scaled(CW, 100), scaled(LH, 100)), (CW, LH));
        assert_eq!(scaled(CW, 200), CW * 2);
        assert_eq!(scaled(LH, 150), LH * 3 / 2);
        // Never zero, whatever the arithmetic says: a cell of no width is a
        // division by zero everywhere downstream.
        assert_eq!(scaled(1, 100), 1);
    }

    /// Zoom composes with an overlay's own scale onto one of the four steps —
    /// which is what keeps the face cache bounded while a heading inside a
    /// magnified pane still draws larger than the text around it.
    #[test]
    fn a_windows_zoom_and_a_lines_scale_compose_onto_a_step() {
        let compose =
            |pct: u16, zoom: u16| scale_step((u32::from(pct) * u32::from(zoom) / 100) as u16);
        // An unzoomed pane is exactly what it always was.
        for pct in SCALE_STEPS {
            assert_eq!(compose(pct, 100), pct);
        }
        // Body text in a zoomed pane is the zoom itself.
        assert_eq!(compose(100, 150), 150);
        // A heading in a zoomed pane is bigger still, and snapped.
        assert_eq!(compose(150, 150), 200);
        assert_eq!(compose(125, 125), 150);
        // ...and every answer is a step the cache can hold.
        for pct in SCALE_STEPS {
            for zoom in zemacs_core::frame::ZOOM_STEPS {
                assert!(SCALE_STEPS.contains(&compose(pct, zoom)));
            }
        }
    }

    /// The zoom levels a window may be at have to be sizes the face cache can
    /// hold — the two lists are one list written twice, and a drift between
    /// them is an unbounded cache.
    #[test]
    fn the_zoom_steps_are_the_scale_steps() {
        assert_eq!(SCALE_STEPS, zemacs_core::frame::ZOOM_STEPS);
    }

    /// A click in a zoomed pane lands on the character the eye is over. The
    /// same test as `a_click_lands_on_the_character_under_it`, in a pane whose
    /// cells are twice the size — the case that goes wrong if the draw loop and
    /// the click map are handed different units.
    #[test]
    fn a_click_in_a_zoomed_pane_lands_on_the_character_under_it() {
        let (cw, lh) = (scaled(CW, 200), scaled(LH, 200));
        let pane = Area { x: 0, y: 0, w: 40 * cw, h: 9 * lh + 2 * PAD };
        let set = Settings::default();
        let buf = Buffer::from_str("alpha\nbeta\n");
        let win = Window {
            id: 0,
            buffer: buf.id,
            cursor: 0,
            scroll: 0,
            viewport_lines: 8,
            wrap_cols: 0,
            zoom: 200,
        };
        let doc = doc_rect(pane, STATUS, 0);
        let gutter = gutter_w(&buf, &set, cw);
        let ed = Editor::new();
        // The pane's own cell and row, the body's ascent — what `click_target`
        // builds for a zoomed window.
        let m = Metrics { editor: &ed, cell_w: cw, line_h: lh, ascent: LH * 3 / 4 };
        let hit = |row: i32, col: i32| {
            let x = doc.x + gutter + col * cw + cw / 2;
            let y = doc.y + row * lh + lh / 2;
            offset_at(m, &buf, &win, &set, pane, STATUS, x, y)
        };
        assert_eq!(hit(0, 0), 0);
        assert_eq!(hit(0, 3), 3, "'h' of alpha");
        assert_eq!(hit(1, 0), 6, "'b' of beta, one zoomed row down");
        assert_eq!(hit(1, 2), 8);
    }
}

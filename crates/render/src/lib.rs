//! zemacs-render — the SDL3 window and text renderer.
//!
//! The whole frame is drawn with two primitives: filled rectangles
//! (`Canvas::fill_rect`) and single-glyph textures blitted at monospace cell
//! positions. That is *why* SDL instead of a GPU text stack: the cursor, the
//! visual selection, the current-line highlight and the modeline — bevel and
//! all — are just rects, and the text is a grid — no atlas, no pipeline, and no
//! shaping but the one a run of operators gets (`ligature.rs`).
//!
//! Glyphs are cached one texture per `char`, rasterised white/blended once and
//! recoloured per draw with `set_color_mod`. So a frame costs one `copy` per
//! visible cell and zero rasterisation after the first sighting of a character.
//! The cache is thrown away when the font size (or the display's DPI) changes.
//!
//! Everything is measured in *cells*: `cell_w` is the font's advance for `'M'`
//! and `line_h` is the font's own line spacing. Layout therefore assumes a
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
//! the rows below. Core owns the scroll position, a buffer line plus the
//! rows of it above the top edge (`Viewport::scroll_row`), and counts rows with
//! the same `zemacs_core::rows` functions this crate draws by — so a wrapped
//! line taller than the pane, a heading or a figure can be scrolled through row
//! by row, the top line drawn higher and clipped at the pane's edge.
//!
//! There is one thing a pane can show that is not a grid: a **scene**, a tree
//! laid out in pixels by `crates/gui` and painted by [`Renderer::draw_pane_scene`].
//! It is a second *layout*, not a second renderer — the faces, the glyph cache,
//! the image uploads, the clip and the frame digest are all the ones above, and
//! `docs/gui.org` says why that is the constraint the whole design was built
//! around. See `scene.rs`.
//!
//! The files, each one more `impl Renderer` block, plus the free functions it
//! leans on, over the types declared here:
//!
//! - `lib.rs` — `Renderer` and the types more than one file reads (`Caret`,
//!   `Cut`, `Face`, `FaceKey`, `Area`, `Metrics`, `Row`, `LineStyle`,
//!   `LineBox`), the margins every surface shares, and colour mixing.
//! - `frame.rs` — the window: `new`, `sync`, the frame loop `render`,
//!   `present`, `save_png`, and whether the frame changed.
//! - `font.rs` — finding fonts, opening faces, the face cache's bound, and
//!   which face a cut or a single character is set in.
//! - `typeface.rs` — one open font, and where a family keeps its regular, its
//!   bold and its italic.
//! - `boxes.rs` — box drawing and block elements, drawn to the cell they fill.
//! - `titlebar.rs`, `titlebar.m` — on macOS, the window's title bar made ours: the
//!   strip runs under it, and its three lights stand in the middle of that.
//! - `tabs.rs` — the strip along the top: the tabs, or the name of the buffer.
//! - `cards.rs` — the ground a frame's windows stand on, a window as a rounded
//!   card, the divider between two, and the bar and buttons of a float.
//! - `draw.rs` — the primitives everything is drawn with: the frame digest,
//!   the clip, fills and rounded panels, glyph and image blits, and the
//!   textures behind them.
//! - `document.rs` — one pane's text (`draw_document`) and a terminal's grid.
//! - `page.rs` — a page that says how its lines are drawn (a *sheet*, as magit's
//!   are): its cards, chips, keys and graph, and the highlight that is its cursor.
//! - `sheet.rs` — where everything on one of those is, for the drawing and for the
//!   mouse.
//! - `ligature.rs` — programming ligatures: which operators of a row are drawn
//!   as one string, and the textures of the ones the font joins.
//! - `git_marks.rs` — the bars beside changed lines and the inline blame.
//! - `line_marks.rs` — what is behind a line because of where you are: the mark
//!   on the cursor's, the selection as one shape, what a search found.
//! - `guides.rs` — the lines down the indentation of code.
//! - `cursor.rs` — the cursor's shapes, its way from place to place, its blink.
//! - `backdrop.rs` — the ground of a page and the look's picture on it, behind
//!   the one function that puts any part of it back.
//! - `scroll_bar.rs` — the thumb over a window's right edge, and dragging it.
//! - `shapes.rs` — boxes with a radius to each corner, and drawing inside a clip.
//! - `lines.rs` — the arithmetic of a line with no window: the text
//!   rectangle, wrapping and truncation, folds, the gutter, overlays and type
//!   scale, and the rows an image claims.
//! - `hit.rs` — what the mouse landed on: a buffer offset, a whole line, a wheel
//!   step, a modeline segment, a gutter row, a context-menu row, a place in a
//!   floating surface.
//! - `strip.rs` — the modeline's arithmetic: how tall it is, which parts fit and
//!   where each goes, for the drawing and the pointer alike.
//! - `mode_line.rs` — drawing the modeline, the prompt typed in it, and what the
//!   pointer does on it. Not `modeline.rs`: `modeline` is already
//!   `zemacs_core::modeline`, which the code names by that path.
//! - `chrome.rs` — the colours of the editor's own furniture, derived from the theme:
//!   its one ground, what can be read there, the panels, a raised edge.
//! - `signs.rs` — the slope a slanted modeline's blocks end at, and the logo made small.
//! - `dashboard.rs` — the dashboard: the theme's picture, the menu as a card, and
//!   what to drop when the window is short.
//! - `dashboard_text.rs` — the same menu as a terminal would have it.
//! - `popup.rs` — the floating surfaces: what they share (their colours, names of keys,
//!   the chosen row, what of them can be pressed), and the small ones, which are
//!   completion at the cursor and its documentation, the right-click menu, the
//!   hover box and the notice.
//! - `palette.rs` — the picker: the words typed, the candidates, the preview.
//! - `which_key.rs` — the panel of what can follow the keys typed so far.
//! - `transient.rs` — the panel of a transient: a command's arguments and keys.
//! - `slide.rs` — a view a key moved, drawn on its way there over a few frames.
//! - `scene.rs` — scenes: measuring for `crates/gui`, and the layouts kept.
//! - `scene_paint.rs` — a scene painted: boxes, words, the rows of lists, and
//!   what the pointer and the keyboard are on.
//! - `video.rs` — a film in a pane: the picture, and the time over its foot.
//! - `tests/` — the unit tests, by topic.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use sdl3::pixels::{Color, PixelFormat};
use sdl3::rect::Rect;
use sdl3::render::{BlendMode, Texture, TextureCreator, WindowCanvas};
use sdl3::surface::Surface;
use sdl3::ttf::Sdl3TtfContext;
use sdl3::video::WindowContext;
use zemacs_core::display::{
    char_cells, on_line, str_cells, visual_col, wrap_row_of, wrap_row_range,
};
use zemacs_core::modeline;
use zemacs_core::rows::{
    films_under, hidden_rows, image_rows, lay_out, line_rows, scale_step, scaled, sub_row_px, visible_cols, Laid,
    Metrics, Pane, Picture, PICTURE_CELL, SCALE_STEPS,
};
use zemacs_core::{
    dashboard::Row as Dash, fold_starts_in, Align, Buffer, BufferId, BufferKind,
    CompletionStyle, Editor, FaceStyle, HlKind, Image, ImageId, LineOverflow, Mode, Overlay,
    Completion, ContextMenu, Hide, Settings, Span, Theme, Viewport, Window,
};
// `zemacs_gui::Rect` is deliberately not imported: `Rect` in this file is
// SDL's, and three rectangle types in one namespace is how a blit ends up in
// the wrong coordinate space. The scene's is spelled out where it is used.
use zemacs_gui::{
    FaceId, Family, Frame as SceneFrame, Layout, Measure, Node, Run, Scene, Style,
};
use zemacs_term::Screen;

mod backdrop;
mod boxes;
mod cards;
mod chrome;
mod cursor;
mod dashboard;
mod dashboard_text;
mod document;
mod draw;
mod font;
mod frame;
mod git_marks;
mod guides;
mod hit;
mod kit;
mod ligature;
mod line_marks;
mod lines;
mod mode_line;
mod page;
mod palette;
mod popup;
mod scene;
mod scene_paint;
mod scroll_bar;
mod shapes;
mod sheet;
mod signs;
mod slide;
mod strip;
mod tabs;
mod titlebar;
mod transient;
mod typeface;
mod video;
mod which_key;
#[cfg(test)]
mod tests;

pub use chrome::panel_colors;
pub use dashboard::Stage;
pub use font::monospace_fonts;
pub use hit::LineOnScreen;
pub use lines::gutter_on;
pub use mode_line::StripHit;
pub use popup::Spot;
pub use scene_paint::TEXT_BAR;
pub use scroll_bar::BarId;
pub use sheet::PageHit;
use boxes::*;
use cards::*;
use chrome::*;
use draw::*;
use font::*;
use kit::*;
use ligature::*;
use lines::*;
use mode_line::*;
use palette::*;
use popup::*;
use scene::*;
use sheet::*;
use signs::*;
use strip::*;
use tabs::*;
use typeface::*;

/// Outer margin, in pixels, around the text area and inside the modeline.
const PAD: i32 = 8;

/// Vertical breathing room inside a panel of text. Half of [`PAD`], because a full
/// one between every rule and row makes it look inflated.
const PADV: i32 = 4;

/// Drawn on the visible head of a fold. Emacs writes `...`; one ellipsis costs
/// one column instead of three and reads the same, which matters because it is
/// spent out of the line's own text.
const FOLD_MARKER: char = '…';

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
    /// The face of the editor's own words, or `None` where the look wants them in
    /// the coding font: [`find_ui_font`], unless a theme named a file.
    ui_path: Option<PathBuf>,
    /// The look as of the last [`Renderer::sync`], for everything that draws and
    /// is not handed an editor.
    look: zemacs_core::Look,
    /// Physical pixels to a point.
    density: f32,
    /// What shadows and glows are drawn in: a dark drawn from the theme's ground,
    /// and its accent.
    shade: Color,
    glow: Color,
    /// Where the highlight of each window that shows a sheet has got to.
    glides: HashMap<zemacs_core::WindowId, page::Glide>,
    /// How solid what is being drawn is: [`Renderer::faded`].
    alpha: f32,
    motions: Motions,
    /// The spread boxes shadows are made of, by corner and spread.
    blurs: HashMap<(i32, i32), Option<Texture<'static>>>,
    /// What is behind the text, and the page the pane being drawn is a part of.
    grounds: backdrop::Grounds,
    sheet: Area,
    /// The cursors of the active pane, and the scroll bars of all of them.
    carets: cursor::Carets,
    bars: scroll_bar::Bars,
    /// The other shapes chrome is cut from.
    stamps: HashMap<Stamp, Option<Texture<'static>>>,
    /// The tabs, where they were last drawn.
    strip: TabStrip,
    /// The shipped coding face and the [`SYMBOL_CANDIDATES`] this box actually
    /// has, in order — the chain a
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
    /// `(1 + SYMBOL_CANDIDATES.len()) * SCALE_STEPS.len()` faces are open, each capped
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
    /// Box drawing characters by the size of cell each was made for. See
    /// [`Renderer::draw_box`].
    boxes: HashMap<(char, i32, i32), Option<Texture<'static>>>,
    /// The few shapes of the chrome that are no rectangle, by size. See
    /// [`Renderer::draw_shape`].
    shapes: HashMap<(Shape, i32, i32), Option<Texture<'static>>>,
    /// One alpha mask per icon and size, white like a corner's and inked at blit
    /// time, so a listing of a thousand folders is one texture. `None` records a
    /// file that is not there or is not an SVG, so it is not read every frame.
    ///
    /// Dropped with the images by [`Renderer::sync`], since the size is the
    /// type's. ponytail: and by nothing else, so an icon edited on disk shows
    /// its old shape until the font size changes or the editor restarts. The
    /// file's modification time in the key is the upgrade.
    icons: HashMap<(std::sync::Arc<str>, u32), Option<Texture<'static>>>,
    /// What the pages on screen remember: their layouts, what the pointer is on,
    /// how far each has got to.
    scenes: scene_paint::Scenes,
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
    /// to this. `grep 'self.canvas'` in this crate is the whole audit.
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
    /// The logo small, with whose it is and how tall. See [`Renderer::draw_logo`].
    small_mark: Option<(ImageId, i32, Option<(i32, Texture<'static>)>)>,
    /// The first dashboard of the last frame that had a full-screen scene behind it.
    stage: Option<Stage>,
    /// Whether the last frame had room anywhere for the theme's picture.
    pictured: bool,
    /// Where the last frame drew each row of a dashboard, and in which window, for
    /// the pointer.
    dash_rows: Vec<(zemacs_core::frame::WindowId, Area, usize)>,
    /// `Settings::line_spacing` as last synced, and the pixels it puts *above*
    /// the glyphs of a body row — half the extra, so text sits centred in a row
    /// taller than its font. [`Renderer::draw_glyph`] is the one place it is
    /// spent; `ascent` already includes it, so everything placed off the
    /// baseline (images, LaTeX) moves with the text.
    line_pct: i32,
    lead: i32,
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
    /// How far each document pane's drawn view is from its real one. Rebuilt
    /// every frame from the panes drawn, so a window that closed, or that went
    /// to a terminal and back, starts at rest.
    slides: HashMap<zemacs_core::frame::WindowId, slide::Slide>,
    /// The texture each film on screen is uploaded into, by the film's id, and
    /// dropped when no pane shows it: a big one is 12 MB of the machine's memory.
    films: HashMap<u64, video::Reel>,
    /// The picture each film is at, for the frame being drawn.
    pictures: Vec<(u64, std::sync::Arc<zemacs_video::Frame>)>,
    /// Where the last frame drew each film, lowest first.
    placed: Vec<video::Placed>,
    /// What of the floating surfaces can be pressed, as the last frame drew them,
    /// lowest first.
    spots: Vec<(Area, Spot)>,
    /// Where the pointer is, while it is what is being used: a row lights under it.
    /// Typing puts it away, or the row it was left on would stay lit under a list
    /// that is changing.
    pointer: Option<(i32, i32)>,
    /// What the modeline remembers, and the heights of the frame's own and of the head
    /// over each pane, which are nothing where every window has a modeline.
    modeline: Kept,
    foot_h: i32,
    head_h: i32,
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
        self.body.runs.clear();
        self.bold.runs.clear();
        self.faces.clear();
        self.images.clear();
        self.icons.clear();
        self.films.clear();
        self.grounds = backdrop::Grounds::default();
        // Read before the renderer goes: `window()` walks through the context we
        // are about to free.
        titlebar::drop(self.native_window());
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

/// One font opened at one size and style, with the glyphs it has rasterised.
///
/// Bundled rather than two parallel maps because they die together: a texture
/// cached from one `Font` is meaningless against another, so anything that drops
/// the font must drop the glyphs in the same move.
struct Face {
    font: Font,
    glyphs: HashMap<char, Option<Glyph>>,
    /// The same for the runs of operators it has been asked to join, `None` for
    /// one it draws as plain characters. See [`MAX_FACE_RUNS`].
    runs: HashMap<Box<str>, Option<(Texture<'static>, u32, u32)>>,
    /// [`Face::ligates`]'s answer, once it has been asked.
    ligates: OnceCell<bool>,
    /// The words of typeset text it has set, each behind a blank. See
    /// [`Face::word`].
    words: HashMap<Box<str>, Option<(Texture<'static>, u32, u32)>>,
    /// How wide each word it has measured is. See [`Face::word_width`].
    widths: RefCell<HashMap<Box<str>, f32>>,
    /// Its advance in whole pixels: the cell of a monospace face, which is what a
    /// run's texture is measured in.
    advance: i32,
    /// A blank's, in fractions of one.
    space: f32,
}

/// A character's texture, with its width and height.
///
/// The size is needed on every blit, and asking SDL for it is four property
/// lookups — each validating the handle in a hash table — per glyph per frame,
/// which sampled at close to a millisecond of a keystroke's draw on a full
/// screen of text. It is fixed the moment a glyph is rasterised, so it is kept.
struct Glyph {
    tex: Texture<'static>,
    w: u32,
    h: u32,
    /// How far left of the cell its ink begins, and how far above the line.
    lean: i32,
    rise: i32,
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
    /// What the badge says, when it is not the kind's own letter.
    mark: Option<&'a str>,
    label: &'a str,
    detail: &'a str,
}

/// One overlay's claim on a line, in line-relative source char offsets.
type OverlayRun<'a> = (usize, usize, &'a Overlay);

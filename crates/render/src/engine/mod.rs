//! What everything on the screen is drawn on.
//!
//! The rest of this crate draws with rectangles and textures, through the names
//! `sdl3::render` gives them: [`WindowCanvas`], [`TextureCreator`], [`Texture`].
//! These are those names over something else. A draw is *written down* and nothing
//! is drawn until [`WindowCanvas::present`] or [`WindowCanvas::read_pixels`], which
//! is worth three things:
//!
//! - **A frame nobody will see costs nothing.** `Renderer::render` draws a frame to
//!   find out whether it is a new one, and most are not. Those are dropped here,
//!   having never been near the graphics card.
//! - **Text is one draw and not four thousand.** Glyphs live on shared pages
//!   ([`atlas`]), so a run of them, and the rectangles between them, are one batch.
//! - **What needs the whole picture can have it.** Glass blurs what is under it, a
//!   layer is drawn apart and put back, and the numbers of every shape go to the
//!   card in one piece before the first of them is drawn.
//!
//! Two things can do the drawing. A graphics card, through SDL's own renderer over
//! its GPU interface and the shaders of `shapes.metal` ([`gpu`]); and where there
//! is none, SDL's renderer as it always was, with the shapes worked out by the
//! processor ([`soft`]). [`run`] goes through the list for both.
//!
//! - `mod.rs`: the canvas, the list, and which of the two it is
//! - `atlas.rs`: textures, and the pages the small ones share
//! - `gpu.rs`: the device, its shaders, and a frame on its way to the window
//! - `run.rs`: the list, drawn
//! - `shape.rs`: a shape written down as numbers
//! - `soft.rs`: those numbers drawn without a card
//! - `trace.rs`: outlines filled in, and blurred, once each
//! - `tube.rs`: the finished frame behind the glass of an old screen

mod atlas;
mod gpu;
mod run;
mod shape;
mod soft;
#[cfg(test)]
mod tests;
mod trace;
mod tube;

pub(crate) use atlas::{Texture, TextureCreator};
pub(crate) use sdl3::render::BlendMode;
pub(crate) use shape::{Back, Fill, Form, Program, Stamp, FAR};
pub(crate) use trace::{Pen, Traces};
pub(crate) use tube::Tube;

use atlas::Store;
use sdl3::pixels::Color;
use sdl3::rect::Rect;
use sdl3::render::{ClippingRect, FPoint, FRect};
use sdl3::surface::Surface;
use sdl3::sys::render as r;
use sdl3::video::Window;
use std::rc::Rc;

/// A texture, or nothing for a plain rectangle.
pub(super) type Raw = *mut r::SDL_Texture;

/// A rectangle of a texture in its own pixels, where it goes, and what it is
/// multiplied by. `from` is no place at all for a plain rectangle.
#[derive(Clone, Copy, Debug)]
pub(super) struct Quad {
    to: [f32; 4],
    from: [f32; 4],
    ink: [u8; 4],
}

const PLAIN: [f32; 4] = [-1.0; 4];

/// One shape: where its corners are, what they are in the drawing, and what part
/// of the texture is there. Its record is `rec` on in the list's numbers.
#[derive(Clone, Copy, Debug)]
pub(super) struct Patch {
    rec: u32,
    /// From a square of side 1 to the pixels it covers, and to the drawing.
    out: [f32; 6],
    inn: [f32; 6],
    /// The part of the texture over that square.
    uv: [f32; 4],
}

type Clip = Option<Rect>;
type Span = std::ops::Range<usize>;

pub(super) enum Op {
    Clear(Color),
    Quads { tex: Raw, blend: BlendMode, clip: Clip, span: Span },
    Turned { tex: Raw, quad: Quad, angle: f64, clip: Clip },
    Shapes { tex: Raw, clip: Clip, span: Span },
    /// The picture under this box, filtered, and then this shape filled with it.
    Glass { patch: Patch, area: Rect, blur: f32, matrix: Option<u32>, clip: Clip },
    /// What follows goes on a picture of its own, this much of the one under it.
    Push { area: Rect },
    /// And back again, within the clip there was before it.
    Pop(Back, Clip),
    /// The finished picture, seen through the glass of a tube: its three rows of
    /// numbers, and how far its light spills.
    Screen { rec: u32, spill: f32 },
    /// An author's shader, run on a texture of its own.
    Run { on: Raw, serial: u64, size: (u32, u32), program: Box<Program> },
}

/// Everything drawn since the last frame.
#[derive(Default)]
pub(super) struct List {
    ops: Vec<Op>,
    quads: Vec<Quad>,
    patches: Vec<Patch>,
    /// What the shapes are, four at a time: `shape.rs`.
    numbers: Vec<[f32; 4]>,
    /// The layers not yet put back: where each began, and the masks of it that are
    /// to be as large as it.
    open: Vec<(usize, Vec<usize>)>,
    /// How many layers and glasses there have been: see [`shape::MOST_LAYERS`].
    layers: u32,
    digest: u64,
}

pub(crate) struct WindowCanvas {
    pub(crate) renderer_name: String,
    raw: *mut r::SDL_Renderer,
    pub(super) store: Rc<Store>,
    card: Option<gpu::Card>,
    list: List,
    clip: Clip,
    color: Color,
    run: run::Kept,
    /// Textures that a frame nobody saw was to have been run on.
    unrun: Vec<u64>,
    /// The last field, because it goes last: a renderer has to be gone before the
    /// window it draws on is.
    window: Window,
}

impl WindowCanvas {
    /// A canvas on `window`: the graphics card's, and SDL's own choice where that
    /// cannot be had or `ZEMACS_RENDERER` names another.
    pub(crate) fn open(window: Window) -> anyhow::Result<Self> {
        let asked = std::env::var("ZEMACS_RENDERER").ok().filter(|s| !s.is_empty());
        let mut card = None;
        if asked.as_deref().is_none_or(|a| a == "gpu") {
            match gpu::Card::open(&window) {
                Ok(c) => card = Some(c),
                // Said only to somebody who asked for it. Without a card the editor
                // looks the same and draws slower, which is not news on every start.
                Err(e) if asked.is_some() => eprintln!("zemacs: no graphics card: {e}"),
                Err(_) => {}
            }
        }
        let raw = match &card {
            Some(c) => c.renderer(),
            None => {
                let name = asked.filter(|a| a != "gpu").and_then(|a| std::ffi::CString::new(a).ok());
                let open = |name: *const std::ffi::c_char| unsafe { r::SDL_CreateRenderer(window.raw(), name) };
                let mut raw = name.as_ref().map_or(std::ptr::null_mut(), |n| open(n.as_ptr()));
                if raw.is_null() {
                    raw = open(std::ptr::null());
                }
                if raw.is_null() {
                    anyhow::bail!("SDL renderer: {}", sdl3::get_error());
                }
                // Off by default in SDL3, and it is what paces the editor's loop.
                if !unsafe { r::SDL_SetRenderVSync(raw, 1) } {
                    eprintln!("zemacs: vsync unavailable, falling back to the frame timer");
                }
                raw
            }
        };
        let renderer_name = match &card {
            Some(_) => "gpu".to_string(),
            None => unsafe {
                let name = r::SDL_GetRendererName(raw);
                if name.is_null() { "unknown".into() } else { std::ffi::CStr::from_ptr(name).to_string_lossy().into_owned() }
            },
        };
        let store = Rc::new(Store::new(raw, card.is_none()));
        Ok(WindowCanvas {
            renderer_name,
            raw,
            store,
            card,
            list: List::default(),
            clip: None,
            color: Color::RGB(0, 0, 0),
            run: run::Kept::default(),
            unrun: Vec::new(),
            window,
        })
    }

    /// Whether a graphics card is doing the drawing.
    pub(crate) fn has_card(&self) -> bool {
        self.card.is_some()
    }

    /// Whether the window can be behind the glass of a [`Tube`]. With a card it can, and
    /// for a picture taken without one. A window somebody is typing in without one is
    /// not: it would be most of a tenth of a second behind every key.
    pub(crate) fn has_glass(&self) -> bool {
        self.card.is_some() || self.window.subsystem().current_video_driver() == "dummy"
    }

    pub(crate) fn raw(&self) -> *mut r::SDL_Renderer {
        self.raw
    }

    /// Whether anybody could be looking at the window, and so whether anything that
    /// only moves is worth drawing.
    pub(crate) fn can_be_seen(&self) -> bool {
        use sdl3::sys::video as v;
        // SAFETY: the window is ours, and lives as long as this.
        let flags = unsafe { v::SDL_GetWindowFlags(self.window.raw()) };
        flags & (v::SDL_WINDOW_HIDDEN | v::SDL_WINDOW_MINIMIZED | v::SDL_WINDOW_OCCLUDED) == v::SDL_WindowFlags(0)
    }

    /// Whether it can be, and has the keyboard: somebody is at it.
    pub(crate) fn is_watched(&self) -> bool {
        use sdl3::sys::video as v;
        let flags = unsafe { v::SDL_GetWindowFlags(self.window.raw()) };
        self.can_be_seen() && flags & v::SDL_WINDOW_INPUT_FOCUS != v::SDL_WindowFlags(0)
    }

    /// Get an author's shader ready to be drawn with as `id`. A machine without a
    /// card has nothing to run one, and says so.
    pub(crate) fn compile(&mut self, id: u64, source: &str) -> Result<(), String> {
        match &mut self.card {
            None => Err("no graphics card".into()),
            Some(card) if card.has(id) => Ok(()),
            Some(card) => card.compile(id, source),
        }
    }

    /// Let go of the shaders that are not in `used`, once there are more than any
    /// page or theme has a use for. Not at once: one that is out of sight for a
    /// moment would be compiled again when it comes back.
    pub(crate) fn keep_programs(&mut self, used: &[u64]) {
        if let Some(card) = self.card.as_mut().filter(|c| c.programs() > 24) {
            card.keep_programs(|id| used.contains(&id));
        }
    }

    pub(crate) fn window(&self) -> &Window {
        &self.window
    }

    pub(crate) fn window_mut(&mut self) -> &mut Window {
        &mut self.window
    }

    pub(crate) fn output_size(&self) -> Result<(u32, u32), sdl3::Error> {
        Ok(self.window.size_in_pixels())
    }

    pub(crate) fn texture_creator<T>(&self) -> TextureCreator<T> {
        TextureCreator::new(self.store.clone())
    }

    pub(crate) fn set_draw_color(&mut self, color: impl Into<Color>) {
        self.color = color.into();
    }

    pub(crate) fn set_clip_rect(&mut self, clip: impl Into<ClippingRect>) {
        self.clip = match clip.into() {
            ClippingRect::Some(r) => Some(r),
            ClippingRect::Zero => Some(Rect::new(0, 0, 0, 0)),
            ClippingRect::None => None,
        };
    }

    pub(crate) fn clip_rect(&self) -> ClippingRect {
        self.clip.map_or(ClippingRect::None, ClippingRect::Some)
    }

    pub(crate) fn clear(&mut self) {
        // Nothing under it can be seen, so none of it is drawn.
        self.list.clear();
        self.list.ops.push(Op::Clear(self.color));
    }

    pub(crate) fn fill_rect(&mut self, rect: impl Into<Option<FRect>>) -> Result<(), sdl3::Error> {
        let Some(to) = rect.into() else { return Ok(()) };
        let c = self.color;
        self.quad(None, BlendMode::Blend, Quad { to: [to.x, to.y, to.w, to.h], from: PLAIN, ink: [c.r, c.g, c.b, c.a] });
        Ok(())
    }

    pub(crate) fn copy(&mut self, tex: &Texture, src: impl Into<Option<FRect>>, dst: impl Into<Option<FRect>>) -> Result<(), sdl3::Error> {
        let quad = self.quad_of(tex, src.into(), dst.into());
        self.quad(Some(tex), tex.blend(), quad);
        Ok(())
    }

    /// [`WindowCanvas::copy`], turned by `angle` degrees about its middle.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn copy_ex(
        &mut self,
        tex: &Texture,
        src: impl Into<Option<FRect>>,
        dst: impl Into<Option<FRect>>,
        angle: f64,
        _center: Option<FPoint>,
        _flip_horizontal: bool,
        _flip_vertical: bool,
    ) -> Result<(), sdl3::Error> {
        let quad = self.quad_of(tex, src.into(), dst.into());
        self.list.ops.push(Op::Turned { tex: tex.raw(), quad, angle, clip: self.clip });
        Ok(())
    }

    fn quad_of(&self, tex: &Texture, src: Option<FRect>, dst: Option<FRect>) -> Quad {
        let [x, y, w, h] = tex.place();
        let from = src.map_or([x, y, w, h], |s| [x + s.x, y + s.y, s.w, s.h]);
        let to = dst.map_or_else(
            || {
                let (w, h) = self.window.size_in_pixels();
                [0.0, 0.0, w as f32, h as f32]
            },
            |d| [d.x, d.y, d.w, d.h],
        );
        Quad { to, from, ink: tex.ink() }
    }

    /// One more rectangle, on the end of the batch before it when that one is on
    /// the same page. A plain one goes with any page, each of which has a white
    /// corner for it.
    fn quad(&mut self, tex: Option<&Texture>, blend: BlendMode, quad: Quad) {
        let at = self.list.quads.len();
        let page = match self.list.ops.last_mut() {
            Some(Op::Quads { tex: t, blend: b, clip, span }) if *b == blend && *clip == self.clip && span.end == at => {
                let mine = tex.map(Texture::raw);
                if mine.map_or_else(|| self.store.is_page(*t), |m| m == *t) {
                    span.end += 1;
                    self.list.quads.push(quad);
                    return;
                }
                mine
            }
            _ => tex.map(Texture::raw),
        };
        let tex = page.unwrap_or_else(|| self.store.any_page());
        self.list.ops.push(Op::Quads { tex, blend, clip: self.clip, span: at..at + 1 });
        self.list.quads.push(quad);
    }

    /// The last thing in a frame: the whole of it, as it is behind the glass of a tube.
    pub(crate) fn screen(&mut self, tube: &Tube) {
        let rows = tube.rows(self.window.size_in_pixels());
        let rec = self.list.numbers.len() as u32;
        self.list.numbers.extend(rows);
        self.list.ops.push(Op::Screen { rec, spill: if tube.glow > 0.0 { tube.spill() } else { 0.0 } });
        rows.iter().flatten().for_each(|n| self.list.note(u64::from(n.to_bits())));
    }

    /// Put the frame on the screen. Blocks until the display is ready for it.
    pub(crate) fn present(&mut self) {
        self.draw();
        match &mut self.card {
            Some(card) => card.show(&self.window),
            None => {
                unsafe { r::SDL_RenderPresent(self.raw) };
            }
        }
        self.done();
    }

    /// The frame's pixels, drawn if they were not, and still to be presented.
    pub(crate) fn read_pixels(&mut self) -> Result<Surface<'static>, sdl3::Error> {
        self.draw();
        let read = unsafe { r::SDL_RenderReadPixels(self.raw, std::ptr::null()) };
        if read.is_null() {
            return Err(sdl3::get_error());
        }
        // SAFETY: SDL made it for the caller, who is the only one to free it.
        Ok(unsafe { Surface::from_ll(read) })
    }

    /// Forget the frame.
    pub(crate) fn discard(&mut self) {
        self.unrun.extend(self.list.ops.iter().filter_map(|op| if let Op::Run { serial, .. } = op { Some(*serial) } else { None }));
        self.list.clear();
        self.done();
    }

    /// The textures [`WindowCanvas::run_on`] was to fill and that were not, their
    /// frame having been dropped.
    pub(crate) fn unrun(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.unrun)
    }

    /// Everything on the list, drawn into the frame.
    fn draw(&mut self) {
        if self.list.ops.is_empty() {
            return;
        }
        let size = self.window.size_in_pixels();
        run::Run::new(self.raw, self.card.as_mut(), &self.store, &mut self.run, &self.list, size).all();
        self.list.clear();
    }

    fn done(&mut self) {
        self.store.bury();
    }

    // --- shapes, layers, glass: `shape.rs` writes them down -------------------

    pub(super) fn list(&mut self) -> (&mut List, Clip) {
        (&mut self.list, self.clip)
    }

    pub(super) fn peek(&self) -> &List {
        &self.list
    }
}

impl List {
    fn clear(&mut self) {
        self.ops.clear();
        self.quads.clear();
        self.patches.clear();
        self.numbers.clear();
        self.open.clear();
        self.digest = 0;
        self.layers = 0;
    }
}

impl Drop for WindowCanvas {
    fn drop(&mut self) {
        // Textures that outlive this find it closed and leave SDL alone: a
        // renderer takes its own with it.
        self.store.close();
        self.run.close(self.raw);
        match self.card.take() {
            Some(card) => card.close(&self.window),
            None => unsafe { r::SDL_DestroyRenderer(self.raw) },
        }
    }
}

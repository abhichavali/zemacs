//! Textures, and the pages the small ones share.
//!
//! A glyph is a few hundred pixels and a screen has thousands, and what costs is
//! not the pixels but changing from one texture to the next. So anything small is
//! put on a page with others, and a line of text is one draw.

use super::soft::Pixels;
use super::{BlendMode, Raw};
use sdl3::pixels::PixelFormat;
use sdl3::surface::Surface;
use sdl3::sys::{pixels::SDL_PIXELFORMAT_ARGB8888, render as r};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::marker::PhantomData;
use std::rc::Rc;

/// The side of a page. A screen of text at a Retina size takes a third of one.
pub(super) const PAGE: u32 = 1024;
/// What is larger than this has a texture to itself.
const SMALL: u32 = 256;
/// The corner of every page that is white, for a plain rectangle to be drawn from.
pub(super) const WHITE: f32 = 1.0;

struct Page {
    raw: Raw,
    /// Rows of textures of about one height: where each begins, how high it is and
    /// how much of it is taken.
    rows: Vec<(u32, u32, u32)>,
    /// How many textures on it are still held. At none it is empty again.
    held: u32,
    pixels: Pixels,
}

/// Every texture of one window, by way of what frees them.
pub(crate) struct Store {
    raw: *mut r::SDL_Renderer,
    pages: RefCell<Vec<Page>>,
    /// Textures dropped while the list may still say to draw them.
    grave: RefCell<Vec<Raw>>,
    open: Cell<bool>,
    made: Cell<u64>,
    /// Whether the pixels are kept for the processor to draw with, and those of
    /// the textures that are not on a page.
    keep: bool,
    kept: RefCell<HashMap<Raw, Pixels>>,
}

impl Store {
    pub(super) fn new(raw: *mut r::SDL_Renderer, keep: bool) -> Self {
        Store { raw, pages: RefCell::default(), grave: RefCell::default(), open: Cell::new(true), made: Cell::new(0), keep, kept: RefCell::default() }
    }

    pub(super) fn is_page(&self, raw: Raw) -> bool {
        self.pages.borrow().iter().any(|p| p.raw == raw)
    }

    /// Any page at all, for its white corner.
    pub(super) fn any_page(&self) -> Raw {
        if let Some(p) = self.pages.borrow().first() {
            return p.raw;
        }
        self.new_page().map_or(std::ptr::null_mut(), |_| self.pages.borrow()[0].raw)
    }

    fn new_page(&self) -> Option<usize> {
        let raw = make(self.raw, PAGE, PAGE)?;
        let mut pixels = Pixels::default();
        let blank = vec![0u8; (PAGE * PAGE * 4) as usize];
        upload(raw, [0, 0, PAGE, PAGE], &blank, PAGE * 4);
        upload(raw, [0, 0, 2, 2], &[255; 16], 8);
        if self.keep {
            pixels = Pixels { w: PAGE as usize, h: PAGE as usize, px: vec![[0; 4]; (PAGE * PAGE) as usize] };
            paste(&mut pixels, 0, 0, 2, 2, &[255; 16], 8);
        }
        let mut pages = self.pages.borrow_mut();
        pages.push(Page { raw, rows: vec![(0, 2, 3)], held: 0, pixels });
        Some(pages.len() - 1)
    }

    /// Room for `w` by `h` and a blank pixel after it each way, so that nothing
    /// bleeds into its neighbour where a picture is stretched.
    fn room(&self, w: u32, h: u32) -> Option<(usize, u32, u32)> {
        for (i, p) in self.pages.borrow_mut().iter_mut().enumerate() {
            if let Some((x, y)) = p.room(w + 1, h + 1) {
                p.held += 1;
                return Some((i, x, y));
            }
        }
        let i = self.new_page()?;
        let p = &mut self.pages.borrow_mut()[i];
        let (x, y) = p.room(w + 1, h + 1)?;
        p.held += 1;
        Some((i, x, y))
    }

    fn put(&self, pixels: &[u8], w: u32, h: u32, pitch: u32) -> Option<Kind> {
        if w > SMALL || h > SMALL {
            let raw = make(self.raw, w, h)?;
            upload(raw, [0, 0, w, h], pixels, pitch);
            if self.keep {
                let mut all = Pixels { w: w as usize, h: h as usize, px: vec![[0; 4]; (w * h) as usize] };
                paste(&mut all, 0, 0, w, h, pixels, pitch);
                self.kept.borrow_mut().insert(raw, all);
            }
            return Some(Kind::Own { raw });
        }
        let (page, x, y) = self.room(w, h)?;
        let mut pages = self.pages.borrow_mut();
        let p = &mut pages[page];
        upload(p.raw, [x, y, w, h], pixels, pitch);
        if self.keep {
            paste(&mut p.pixels, x, y, w, h, pixels, pitch);
        }
        Some(Kind::Page { page, raw: p.raw, x, y })
    }

    /// Free what was dropped, once nothing on the list can want it.
    pub(super) fn bury(&self) {
        for raw in self.grave.borrow_mut().drain(..) {
            unsafe { r::SDL_DestroyTexture(raw) };
            self.kept.borrow_mut().remove(&raw);
        }
        for p in self.pages.borrow_mut().iter_mut().filter(|p| p.held == 0 && p.rows.len() > 1) {
            p.rows.truncate(1);
        }
        let mut pages = self.pages.borrow_mut();
        while pages.len() > 1 && pages.last().is_some_and(|p| p.held == 0) {
            pages.pop().into_iter().for_each(|p| unsafe { r::SDL_DestroyTexture(p.raw) });
        }
    }

    pub(super) fn close(&self) {
        self.open.set(false);
        self.grave.borrow_mut().clear();
        self.pages.borrow_mut().clear();
    }

    pub(super) fn keeps(&self) -> bool {
        self.keep
    }

    /// The pixels of a texture, for `soft.rs`.
    pub(super) fn pixels<T>(&self, raw: Raw, look: impl FnOnce(Option<&Pixels>) -> T) -> T {
        match self.pages.borrow().iter().find(|p| p.raw == raw) {
            Some(p) => look(Some(&p.pixels)),
            None => look(self.kept.borrow().get(&raw)),
        }
    }
}

impl Page {
    fn room(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        // The lowest row it fits in, unless that one is so much too high that a new
        // one would waste less.
        let fits = self.rows.iter_mut().skip(1).filter(|r| r.1 >= h && r.1 <= h + h / 3 + 4 && r.2 + w <= PAGE);
        if let Some(row) = fits.min_by_key(|r| r.1) {
            let x = row.2;
            row.2 += w;
            return Some((x, row.0));
        }
        let y = self.rows.last().map_or(0, |r| r.0 + r.1 + 1);
        // In fours, so that glyphs a pixel apart in height share a row.
        let high = h.next_multiple_of(4);
        if y + high > PAGE || w > PAGE {
            return None;
        }
        self.rows.push((y, high, w));
        Some((0, y))
    }
}

fn paste(page: &mut Pixels, x: u32, y: u32, w: u32, h: u32, from: &[u8], pitch: u32) {
    for row in 0..h {
        let to = (y + row) as usize * page.w + x as usize;
        let from = from[(row * pitch) as usize..].chunks_exact(4).take(w as usize);
        for (to, p) in page.px[to..].iter_mut().zip(from) {
            *to = [p[0], p[1], p[2], p[3]];
        }
    }
}

/// A texture of our own, in the one arrangement of bytes everything here is in:
/// blue, green, red, alpha.
fn make(raw: *mut r::SDL_Renderer, w: u32, h: u32) -> Option<Raw> {
    let tex = unsafe { r::SDL_CreateTexture(raw, SDL_PIXELFORMAT_ARGB8888, r::SDL_TEXTUREACCESS_STATIC, w as i32, h as i32) };
    (!tex.is_null()).then_some(tex)
}

fn upload(raw: Raw, [x, y, w, h]: [u32; 4], pixels: &[u8], pitch: u32) {
    let at = sdl3::sys::rect::SDL_Rect { x: x as i32, y: y as i32, w: w as i32, h: h as i32 };
    unsafe { r::SDL_UpdateTexture(raw, &at, pixels.as_ptr().cast(), pitch as i32) };
}

pub(super) enum Kind {
    Page { page: usize, raw: Raw, x: u32, y: u32 },
    Own { raw: Raw },
}

/// `sdl3::render::Texture`, as far as this crate uses it.
///
/// The lifetime is that type's too, and stands for nothing: a texture here may
/// outlive its window, and is then only a number.
pub(crate) struct Texture<'a> {
    pub(super) kind: Kind,
    store: Rc<Store>,
    size: (u32, u32),
    /// Its own number, never used again: its place on a page may be.
    serial: u64,
    ink: [u8; 4],
    blend: BlendMode,
    lives: PhantomData<&'a ()>,
}

impl Texture<'_> {
    pub(crate) fn raw(&self) -> Raw {
        match &self.kind {
            Kind::Page { raw, .. } | Kind::Own { raw, .. } => *raw,
        }
    }

    pub(crate) fn set_color_mod(&mut self, r: u8, g: u8, b: u8) {
        self.ink = [r, g, b, self.ink[3]];
    }

    pub(crate) fn set_alpha_mod(&mut self, a: u8) {
        self.ink[3] = a;
    }

    /// Whole pixels where it is stretched. Only for one too big for a page, whose
    /// other textures would be drawn that way too; a small one stays as it is.
    pub(crate) fn set_nearest(&mut self) {
        if let Kind::Own { raw } = self.kind {
            unsafe { r::SDL_SetTextureScaleMode(raw, sdl3::sys::surface::SDL_SCALEMODE_NEAREST) };
        }
    }

    pub(crate) fn set_blend_mode(&mut self, blend: BlendMode) {
        self.blend = blend;
    }

    pub(super) fn ink(&self) -> [u8; 4] {
        self.ink
    }

    pub(super) fn blend(&self) -> BlendMode {
        self.blend
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        self.size
    }

    pub(crate) fn serial(&self) -> u64 {
        self.serial
    }

    /// Where it is on its texture, in pixels.
    pub(super) fn place(&self) -> [f32; 4] {
        let (x, y) = match self.kind {
            Kind::Page { x, y, .. } => (x, y),
            Kind::Own { .. } => (0, 0),
        };
        [x as f32, y as f32, self.size.0 as f32, self.size.1 as f32]
    }

    /// The same as shares of it.
    pub(super) fn uv(&self) -> [f32; 4] {
        let (w, h) = match self.kind {
            Kind::Page { .. } => (PAGE as f32, PAGE as f32),
            Kind::Own { .. } => (self.size.0 as f32, self.size.1 as f32),
        };
        let [x, y, pw, ph] = self.place();
        [x / w, y / h, pw / w, ph / h]
    }
}

impl Drop for Texture<'_> {
    fn drop(&mut self) {
        if !self.store.open.get() {
            return;
        }
        match self.kind {
            Kind::Page { page, .. } => self.store.pages.borrow_mut()[page].held -= 1,
            Kind::Own { raw, .. } => self.store.grave.borrow_mut().push(raw),
        }
    }
}

/// `sdl3::render::TextureCreator`, likewise.
pub(crate) struct TextureCreator<T> {
    store: Rc<Store>,
    window: PhantomData<T>,
}

impl<T> TextureCreator<T> {
    pub(super) fn new(store: Rc<Store>) -> Self {
        TextureCreator { store, window: PhantomData }
    }

    pub(crate) fn create_texture_from_surface(&self, surface: &Surface) -> Result<Texture<'static>, sdl3::Error> {
        let turned;
        let surface = if surface.pixel_format_enum() == PixelFormat::ARGB8888 {
            surface
        } else {
            turned = surface.convert_format(PixelFormat::ARGB8888)?;
            &turned
        };
        let size = (surface.width(), surface.height());
        surface.with_lock(|px| self.from_pixels(px, size, surface.pitch())).ok_or_else(sdl3::get_error)
    }

    /// From bytes that are already blue, green, red and alpha.
    pub(crate) fn from_pixels(&self, pixels: &[u8], (w, h): (u32, u32), pitch: u32) -> Option<Texture<'static>> {
        if w == 0 || h == 0 {
            return None;
        }
        self.store.put(pixels, w, h, pitch).map(|kind| self.wrap(kind, (w, h)))
    }

    /// A blank one that can be drawn on: [`super::WindowCanvas::run_on`].
    pub(crate) fn sheet(&self, w: u32, h: u32) -> Option<Texture<'static>> {
        let raw = unsafe { r::SDL_CreateTexture(self.store.raw, SDL_PIXELFORMAT_ARGB8888, r::SDL_TEXTUREACCESS_TARGET, w as i32, h as i32) };
        (!raw.is_null()).then(|| self.wrap(Kind::Own { raw }, (w, h)))
    }

    /// A texture somebody else made, which is freed with this.
    ///
    /// # Safety
    /// It is the renderer's, and nothing else frees it.
    pub(crate) unsafe fn raw_create_texture(&self, raw: Raw) -> Texture<'static> {
        let (mut w, mut h) = (0.0, 0.0);
        unsafe { r::SDL_GetTextureSize(raw, &mut w, &mut h) };
        self.wrap(Kind::Own { raw }, (w as u32, h as u32))
    }

    fn wrap(&self, kind: Kind, size: (u32, u32)) -> Texture<'static> {
        let serial = self.store.made.get() + 1;
        self.store.made.set(serial);
        Texture { kind, store: self.store.clone(), size, serial, ink: [255; 4], blend: BlendMode::Blend, lives: PhantomData }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_gives_each_its_own_room_until_it_is_full() {
        let mut p = Page { raw: std::ptr::null_mut(), rows: vec![(0, 2, 3)], held: 0, pixels: Pixels::default() };
        let mut taken: Vec<[u32; 4]> = vec![[0, 0, 2, 2]];
        let mut n = 0u32;
        loop {
            // Glyphs of several sizes, as they come.
            let (w, h) = (9 + n * 7 % 23, 20 + n * 5 % 31);
            let Some((x, y)) = p.room(w, h) else { break };
            assert!(x + w <= PAGE && y + h <= PAGE);
            for t in &taken {
                assert!(x >= t[0] + t[2] || t[0] >= x + w || y >= t[1] + t[3] || t[1] >= y + h, "{t:?} and {:?}", [x, y, w, h]);
            }
            taken.push([x, y, w, h]);
            n += 1;
        }
        let used: u32 = taken.iter().map(|t| t[2] * t[3]).sum();
        assert!(used * 10 > PAGE * PAGE * 6, "only {}% of a page was any use", used * 100 / PAGE / PAGE);
    }
}

//! The list, drawn: the same walk through it for a graphics card and for the
//! processor, which differ in how a shape is filled and how a layer is put back.

use super::atlas::{Store, PAGE, WHITE};
use super::gpu::{Card, State};
use super::shape::Back;
use super::{soft, Clip, List, Op, Patch, Program, Quad, Raw};
use sdl3::rect::Rect;
use sdl3::sys::blendmode::*;
use sdl3::sys::{pixels::SDL_PIXELFORMAT_ARGB8888, rect::*, render as r};
use zemacs_paint::{Affine, Blend};

/// What is worth keeping from one frame to the next: pictures to draw layers on,
/// and room for corners.
#[derive(Default)]
pub(super) struct Kept {
    spare: Vec<Spare>,
    corners: Vec<Corner>,
    order: Vec<u32>,
    frame: u64,
}

struct Spare {
    raw: Raw,
    size: (u32, u32),
    taken: bool,
    /// The frame it was last wanted in. A layer the size of a window is 13 MB.
    last: u64,
}

impl Kept {
    /// A picture at least `w` by `h`.
    fn take(&mut self, sdl: *mut r::SDL_Renderer, w: u32, h: u32) -> (usize, Raw, (u32, u32)) {
        // In steps, so that a layer that grows a little every frame does not want
        // a new one every frame.
        let (w, h) = (w.max(1).next_multiple_of(64), h.max(1).next_multiple_of(64));
        let fits = |s: &Spare| !s.taken && s.size.0 >= w && s.size.1 >= h && s.size.0 * s.size.1 <= 4 * w * h;
        let found = self.spare.iter().position(fits).unwrap_or_else(|| {
            let raw = unsafe { r::SDL_CreateTexture(sdl, SDL_PIXELFORMAT_ARGB8888, r::SDL_TEXTUREACCESS_TARGET, w as i32, h as i32) };
            self.spare.push(Spare { raw, size: (w, h), taken: false, last: 0 });
            self.spare.len() - 1
        });
        let s = &mut self.spare[found];
        (s.taken, s.last) = (true, self.frame);
        (found, s.raw, s.size)
    }

    fn give(&mut self, which: usize) {
        self.spare[which].taken = false;
    }

    /// Free what has not been wanted for a while.
    fn tidy(&mut self) {
        let frame = self.frame;
        self.spare.retain_mut(|s| {
            s.taken = false;
            let keep = frame - s.last < 30;
            if !keep {
                unsafe { r::SDL_DestroyTexture(s.raw) };
            }
            keep
        });
    }

    pub(super) fn close(&mut self, _: *mut r::SDL_Renderer) {
        // They go with their renderer.
        self.spare.clear();
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Corner {
    at: [f32; 2],
    ink: [f32; 4],
    uv: [f32; 2],
}

/// What is being drawn on: a texture, or nothing for the window's own; and which
/// pixel of the frame its first one is.
#[derive(Clone, Copy)]
struct On {
    raw: Raw,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    /// How large the texture is, which may be more.
    size: (u32, u32),
    spare: Option<usize>,
}

pub(super) struct Run<'a> {
    sdl: *mut r::SDL_Renderer,
    card: Option<&'a mut Card>,
    store: &'a Store,
    kept: &'a mut Kept,
    list: &'a List,
    on: Vec<On>,
    clip: Option<Clip>,
}

impl<'a> Run<'a> {
    pub(super) fn new(
        sdl: *mut r::SDL_Renderer,
        mut card: Option<&'a mut Card>,
        store: &'a Store,
        kept: &'a mut Kept,
        list: &'a List,
        size: (u32, u32),
    ) -> Self {
        kept.frame += 1;
        let raw = card.as_mut().map_or(std::ptr::null_mut(), |c| c.begin(size, &list.numbers));
        let on = vec![On { raw, x: 0, y: 0, w: size.0, h: size.1, size, spare: None }];
        Run { sdl, card, store, kept, list, on, clip: None }
    }

    pub(super) fn all(mut self) {
        self.aim();
        for op in &self.list.ops {
            match op {
                Op::Clear(c) => unsafe {
                    self.cut(None);
                    r::SDL_SetRenderDrawColor(self.sdl, c.r, c.g, c.b, 255);
                    r::SDL_RenderClear(self.sdl);
                },
                Op::Quads { tex, blend, clip, span } => {
                    self.cut(*clip);
                    self.quads(*tex, (*blend).into(), &self.list.quads[span.clone()]);
                }
                Op::Turned { tex, quad, angle, clip } => {
                    self.cut(*clip);
                    self.turned(*tex, quad, *angle);
                }
                Op::Shapes { tex, clip, span } => {
                    self.cut(*clip);
                    self.shapes(*tex, &self.list.patches[span.clone()]);
                }
                Op::Glass { patch, area, blur, matrix, clip } => self.glass(patch, *area, *blur, *matrix, *clip),
                Op::Push { area } => self.push(*area),
                Op::Pop(back, clip) => self.pop(back, *clip),
                Op::Run { on, size, program, .. } => self.program(*on, *size, program),
                Op::Screen { rec, spill } => self.screen(*rec, *spill),
            }
        }
        while self.on.len() > 1 {
            self.pop(&Back::default(), None);
        }
        unsafe {
            r::SDL_SetRenderClipRect(self.sdl, std::ptr::null());
        }
        self.kept.tidy();
    }

    fn here(&self) -> On {
        self.on[self.on.len() - 1]
    }

    /// Draw on what is on top.
    fn aim(&mut self) {
        let on = self.here();
        unsafe { r::SDL_SetRenderTarget(self.sdl, on.raw) };
        self.clip = None;
    }

    /// Only within `clip`, which is in the frame's pixels, and within the layer.
    fn cut(&mut self, clip: Clip) {
        if self.clip == Some(clip) {
            return;
        }
        let on = self.here();
        let to = clip.map(|c| SDL_Rect { x: c.x() - on.x, y: c.y() - on.y, w: c.width() as i32, h: c.height() as i32 });
        let whole = on.spare.map(|_| SDL_Rect { x: 0, y: 0, w: on.w as i32, h: on.h as i32 });
        let to = match (to, whole) {
            (Some(a), Some(b)) => {
                let (x, y) = (a.x.max(b.x), a.y.max(b.y));
                Some(SDL_Rect { x, y, w: ((a.x + a.w).min(b.w) - x).max(0), h: ((a.y + a.h).min(b.h) - y).max(0) })
            }
            (a, b) => a.or(b),
        };
        unsafe { r::SDL_SetRenderClipRect(self.sdl, to.as_ref().map_or(std::ptr::null(), |r| r)) };
        self.clip = Some(clip);
    }

    /// Send corners off, four to a rectangle, with the texture `tex`.
    fn send(&mut self, tex: Raw, blend: SDL_BlendMode, state: Option<State>) {
        let four = self.kept.corners.len() / 4;
        if four == 0 {
            return;
        }
        for i in (self.kept.order.len() / 6) as u32..four as u32 {
            self.kept.order.extend([0, 1, 2, 0, 2, 3].map(|n| i * 4 + n));
        }
        let c = self.kept.corners.as_ptr();
        // SAFETY: SDL copies all of it before it answers, and the strides are those
        // of the struct the pointers go into.
        unsafe {
            r::SDL_SetTextureBlendMode(tex, blend);
            if let Some(state) = state {
                r::SDL_SetGPURenderState(self.sdl, state);
            }
            let stride = std::mem::size_of::<Corner>() as i32;
            r::SDL_RenderGeometryRaw(
                self.sdl,
                tex,
                (&raw const (*c).at).cast(),
                stride,
                (&raw const (*c).ink).cast(),
                stride,
                (&raw const (*c).uv).cast(),
                stride,
                four as i32 * 4,
                self.kept.order.as_ptr().cast(),
                four as i32 * 6,
                4,
            );
            if state.is_some() {
                r::SDL_SetGPURenderState(self.sdl, std::ptr::null_mut());
            }
        }
        self.kept.corners.clear();
    }

    fn quads(&mut self, tex: Raw, blend: SDL_BlendMode, quads: &[Quad]) {
        let on = self.here();
        let (ox, oy) = (on.x as f32, on.y as f32);
        if self.store.keeps() {
            return self.quads_one_by_one(tex, blend, quads, (ox, oy));
        }
        let (tw, th) = match self.store.is_page(tex) {
            true => (PAGE as f32, PAGE as f32),
            false => {
                let (mut w, mut h) = (0.0, 0.0);
                unsafe { r::SDL_GetTextureSize(tex, &mut w, &mut h) };
                (w.max(1.0), h.max(1.0))
            }
        };
        self.kept.corners.reserve(quads.len() * 4);
        for q in quads {
            let ink = q.ink.map(|c| f32::from(c) / 255.0);
            let ([x, y, w, h], [u, v, uw, vh]) = (q.to, q.from);
            let (x, y) = (x - ox, y - oy);
            let (u0, v0, u1, v1) = match u < 0.0 {
                true => (WHITE / tw, WHITE / th, WHITE / tw, WHITE / th),
                false => (u / tw, v / th, (u + uw) / tw, (v + vh) / th),
            };
            self.kept.corners.extend([
                Corner { at: [x, y], ink, uv: [u0, v0] },
                Corner { at: [x + w, y], ink, uv: [u1, v0] },
                Corner { at: [x + w, y + h], ink, uv: [u1, v1] },
                Corner { at: [x, y + h], ink, uv: [u0, v1] },
            ]);
        }
        self.send(tex, blend, None);
    }

    /// The same for SDL's software renderer, which copies rectangles many times
    /// faster than it fills triangles.
    fn quads_one_by_one(&mut self, tex: Raw, blend: SDL_BlendMode, quads: &[Quad], (ox, oy): (f32, f32)) {
        unsafe {
            r::SDL_SetTextureBlendMode(tex, blend);
            r::SDL_SetRenderDrawBlendMode(self.sdl, blend);
            for q in quads {
                let to = SDL_FRect { x: q.to[0] - ox, y: q.to[1] - oy, w: q.to[2], h: q.to[3] };
                let [red, green, blue, alpha] = q.ink;
                if q.from[0] < 0.0 {
                    r::SDL_SetRenderDrawColor(self.sdl, red, green, blue, alpha);
                    r::SDL_RenderFillRect(self.sdl, &to);
                } else {
                    let from = SDL_FRect { x: q.from[0], y: q.from[1], w: q.from[2], h: q.from[3] };
                    r::SDL_SetTextureColorMod(tex, red, green, blue);
                    r::SDL_SetTextureAlphaMod(tex, alpha);
                    r::SDL_RenderTexture(self.sdl, tex, &from, &to);
                }
            }
            // Corners are multiplied by these as well, and have colours of their own.
            r::SDL_SetTextureColorMod(tex, 255, 255, 255);
            r::SDL_SetTextureAlphaMod(tex, 255);
        }
    }

    fn turned(&mut self, tex: Raw, q: &Quad, angle: f64) {
        let on = self.here();
        let from = SDL_FRect { x: q.from[0], y: q.from[1], w: q.from[2], h: q.from[3] };
        let to = SDL_FRect { x: q.to[0] - on.x as f32, y: q.to[1] - on.y as f32, w: q.to[2], h: q.to[3] };
        let [red, green, blue, alpha] = q.ink;
        unsafe {
            r::SDL_SetTextureBlendMode(tex, SDL_BLENDMODE_BLEND);
            r::SDL_SetTextureColorMod(tex, red, green, blue);
            r::SDL_SetTextureAlphaMod(tex, alpha);
            r::SDL_RenderTextureRotated(self.sdl, tex, &from, &to, angle, std::ptr::null(), sdl3::sys::surface::SDL_FLIP_NONE);
            // As in `quads_one_by_one`: corners have colours of their own.
            r::SDL_SetTextureColorMod(tex, 255, 255, 255);
            r::SDL_SetTextureAlphaMod(tex, 255);
        }
    }

    /// An author's shader, over the whole of a texture.
    fn program(&mut self, on: Raw, (w, h): (u32, u32), program: &Program) {
        let Some(state) = self.card.as_mut().and_then(|c| c.program(program)) else { return };
        unsafe {
            r::SDL_SetRenderTarget(self.sdl, on);
            r::SDL_SetRenderClipRect(self.sdl, std::ptr::null());
        }
        let (w, h) = (w as f32, h as f32);
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            // Which point it is, in the units the size is said in.
            let ink = [0.0, x * program.uniforms[0], y * program.uniforms[1], 1.0];
            self.kept.corners.push(Corner { at: [x * w, y * h], ink, uv: [0.0, 0.0] });
        }
        self.send(self.store.any_page(), SDL_BLENDMODE_NONE, Some(state));
        self.aim();
    }

    /// Fill shapes.
    fn shapes(&mut self, tex: Raw, patches: &[Patch]) {
        let on = self.here();
        let Some(card) = &self.card else {
            let clip = self.clip.flatten();
            return self.fill_softly(tex, None, patches, clip);
        };
        let state = card.shape;
        for p in patches {
            for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                let (px, py) = Affine(p.out).apply(x, y);
                let (lx, ly) = Affine(p.inn).apply(x, y);
                self.kept.corners.push(Corner {
                    at: [px - on.x as f32, py - on.y as f32],
                    ink: [p.rec as f32, lx, ly, 1.0],
                    uv: [p.uv[0] + x * p.uv[2], p.uv[1] + y * p.uv[3]],
                });
            }
        }
        self.send(tex, SDL_BLENDMODE_BLEND_PREMULTIPLIED, Some(state));
    }

    /// The whole of one picture on another, both at their first pixel.
    fn over(&mut self, tex: Raw, size: (u32, u32), from: [f32; 4], to: [f32; 4], blend: SDL_BlendMode, state: Option<State>, ink: [f32; 4]) {
        let (w, h) = (size.0 as f32, size.1 as f32);
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            self.kept.corners.push(Corner {
                at: [to[0] + x * to[2], to[1] + y * to[3]],
                ink,
                uv: [(from[0] + x * from[2]) / w, (from[1] + y * from[3]) / h],
            });
        }
        self.send(tex, blend, state);
    }

    fn push(&mut self, area: Rect) {
        // What is off the one below is not drawn at all.
        let under = self.here();
        let (x, y) = (area.x().max(under.x), area.y().max(under.y));
        let w = ((area.x() + area.width() as i32).min(under.x + under.w as i32) - x).max(1) as u32;
        let h = ((area.y() + area.height() as i32).min(under.y + under.h as i32) - y).max(1) as u32;
        let (which, raw, size) = self.kept.take(self.sdl, w, h);
        self.on.push(On { raw, x, y, w, h, size, spare: Some(which) });
        self.aim();
        self.blank();
    }

    /// Nothing at all, everywhere on what is being drawn on.
    fn blank(&mut self) {
        unsafe {
            r::SDL_SetRenderClipRect(self.sdl, std::ptr::null());
            r::SDL_SetRenderDrawColor(self.sdl, 0, 0, 0, 0);
            r::SDL_RenderClear(self.sdl);
        }
        self.clip = None;
    }

    fn pop(&mut self, back: &Back, clip: Clip) {
        let Some(top) = self.on.pop() else { return };
        if self.on.is_empty() {
            return self.on.push(top);
        }
        let mut held: Vec<usize> = top.spare.into_iter().collect();
        if self.card.is_none() {
            self.aim();
            self.cut(clip);
            self.pop_softly(&top, back);
        } else {
            let (mut tex, mut size) = (top.raw, top.size);
            if back.blur > 0.1 {
                let (which, raw, s) = self.blurred(tex, size, (top.w, top.h), back.blur);
                held.push(which);
                (tex, size) = (raw, s);
            }
            self.aim();
            self.cut(clip);
            let under = self.here();
            let from = [0.0, 0.0, top.w as f32, top.h as f32];
            let to = [(top.x - under.x) as f32, (top.y - under.y) as f32, top.w as f32, top.h as f32];
            if back.mask {
                // As much of what is there as this is solid, and nothing where this
                // is not.
                let keep = {
                    SDL_ComposeCustomBlendMode(
                        SDL_BLENDFACTOR_ZERO,
                        SDL_BLENDFACTOR_SRC_ALPHA,
                        SDL_BLENDOPERATION_ADD,
                        SDL_BLENDFACTOR_ZERO,
                        SDL_BLENDFACTOR_SRC_ALPHA,
                        SDL_BLENDOPERATION_ADD,
                    )
                };
                self.over(tex, size, from, to, keep, None, [1.0; 4]);
            } else if back.blend == Blend::Normal && back.colours.is_none() && back.turn == Affine::ID {
                self.over(tex, size, from, to, SDL_BLENDMODE_BLEND_PREMULTIPLIED, None, [back.opacity; 4]);
            } else {
                self.put(tex, size, back, &top, &mut held, clip);
            }
        }
        for which in held {
            self.kept.give(which);
        }
        self.clip = None;
    }

    /// A layer put back through `put` in `shapes.metal`.
    fn put(&mut self, tex: Raw, size: (u32, u32), back: &Back, top: &On, held: &mut Vec<usize>, clip: Clip) {
        let under = self.here();
        let mixes = back.blend != Blend::Normal;
        let mut below = (tex, (1u32, 1u32));
        if mixes {
            // It cannot look at what it is drawing on, so it looks at a copy.
            let (which, raw, s) = self.kept.take(self.sdl, under.w, under.h);
            held.push(which);
            unsafe {
                r::SDL_SetRenderTarget(self.sdl, raw);
                r::SDL_SetRenderClipRect(self.sdl, std::ptr::null());
            }
            let all = [0.0, 0.0, under.w as f32, under.h as f32];
            self.over(under.raw, under.size, all, all, SDL_BLENDMODE_NONE, None, [1.0; 4]);
            self.aim();
            self.cut(clip);
            below = (raw, s);
        }
        let Some(card) = &mut self.card else { return };
        let state = card.putting(below.0);
        let (sw, sh) = (size.0 as f32, size.1 as f32);
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            let (lx, ly) = (x * top.w as f32, y * top.h as f32);
            let (px, py) = back.turn.apply(top.x as f32 + lx, top.y as f32 + ly);
            let at = [px - under.x as f32, py - under.y as f32];
            self.kept.corners.push(Corner {
                at,
                ink: [back.rec as f32, at[0] / below.1 .0 as f32, at[1] / below.1 .1 as f32, 1.0],
                uv: [lx / sw, ly / sh],
            });
        }
        let blend = if mixes { SDL_BLENDMODE_NONE } else { SDL_BLENDMODE_BLEND_PREMULTIPLIED };
        self.send(tex, blend, Some(state));
    }

    /// `w` by `h` pixels of a picture, blurred, on another.
    ///
    /// A wide blur is done to a smaller copy: past eight pixels nobody can tell, and
    /// the work of one is by how wide it is.
    fn blurred(&mut self, tex: Raw, size: (u32, u32), (w, h): (u32, u32), blur: f32) -> (usize, Raw, (u32, u32)) {
        let mut from = (None, tex, size);
        let (mut cw, mut ch, mut wide) = (w, h, blur);
        let step = |run: &mut Self, from: &mut (Option<usize>, Raw, (u32, u32)), a: (u32, u32), b: (u32, u32), ink: Option<[f32; 4]>| {
            let (which, raw, s) = run.kept.take(run.sdl, b.0, b.1);
            unsafe { r::SDL_SetRenderTarget(run.sdl, raw) };
            run.blank();
            let state = ink.and_then(|_| run.card.as_ref().map(|c| c.smear));
            let (fa, fb) = ([0.0, 0.0, a.0 as f32, a.1 as f32], [0.0, 0.0, b.0 as f32, b.1 as f32]);
            run.over(from.1, from.2, fa, fb, SDL_BLENDMODE_NONE, state, ink.unwrap_or([1.0; 4]));
            if let Some(old) = from.0.replace(which) {
                run.kept.give(old);
            }
            (from.1, from.2) = (raw, s);
        };
        while wide > 8.0 && cw > 8 && ch > 8 {
            let half = (cw.div_ceil(2), ch.div_ceil(2));
            step(self, &mut from, (cw, ch), half, None);
            (cw, ch) = half;
            wide /= 2.0;
        }
        let ink = [1.0 / from.2 .0 as f32, 0.0, wide, (cw as f32 - 0.5) / from.2 .0 as f32];
        step(self, &mut from, (cw, ch), (cw, ch), Some(ink));
        let ink = [0.0, 1.0 / from.2 .1 as f32, wide, (ch as f32 - 0.5) / from.2 .1 as f32];
        step(self, &mut from, (cw, ch), (cw, ch), Some(ink));
        if (cw, ch) != (w, h) {
            step(self, &mut from, (cw, ch), (w, h), None);
        }
        (from.0.unwrap_or(0), from.1, from.2)
    }

    fn glass(&mut self, patch: &Patch, area: Rect, blur: f32, matrix: Option<u32>, clip: Clip) {
        let on = self.here();
        // The part of it there is any picture under.
        let (x, y) = (area.x().max(on.x), area.y().max(on.y));
        let w = (area.x() + area.width() as i32).min(on.x + on.w as i32) - x;
        let h = (area.y() + area.height() as i32).min(on.y + on.h as i32) - y;
        if w <= 0 || h <= 0 {
            return;
        }
        let (w, h) = (w as u32, h as u32);
        if self.card.is_none() {
            self.cut(clip);
            return self.glass_softly(patch, [x, y, w as i32, h as i32], blur, matrix);
        }
        let from = [(x - on.x) as f32, (y - on.y) as f32, w as f32, h as f32];
        let to = [0.0, 0.0, w as f32, h as f32];
        let (which, raw, size) = self.kept.take(self.sdl, w, h);
        let mut held = vec![which];
        unsafe { r::SDL_SetRenderTarget(self.sdl, raw) };
        self.blank();
        self.over(on.raw, on.size, from, to, SDL_BLENDMODE_NONE, None, [1.0; 4]);
        let (mut tex, mut size) = (raw, size);
        if blur > 0.1 {
            let (which, raw, s) = self.blurred(tex, size, (w, h), blur);
            held.push(which);
            (tex, size) = (raw, s);
        }
        if let Some(rec) = matrix {
            let (which, raw, s) = self.kept.take(self.sdl, w, h);
            held.push(which);
            unsafe { r::SDL_SetRenderTarget(self.sdl, raw) };
            self.blank();
            let state = self.card.as_mut().map(|c| c.putting(tex));
            self.over(tex, size, to, to, SDL_BLENDMODE_NONE, state, [rec as f32, 0.0, 0.0, 1.0]);
            (tex, size) = (raw, s);
        }
        self.aim();
        self.cut(clip);
        // The record says it is a picture; which part of it is under each corner is
        // where that corner is on the screen.
        let p = *patch;
        let (sw, sh) = (size.0 as f32, size.1 as f32);
        for (cx, cy) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            let (px, py) = Affine(p.out).apply(cx, cy);
            let (lx, ly) = Affine(p.inn).apply(cx, cy);
            self.kept.corners.push(Corner {
                at: [px - on.x as f32, py - on.y as f32],
                ink: [p.rec as f32, lx, ly, 1.0],
                uv: [(px - x as f32) / sw, (py - y as f32) / sh],
            });
        }
        let state = self.card.as_ref().map(|c| c.shape);
        self.send(tex, SDL_BLENDMODE_BLEND_PREMULTIPLIED, state);
        for which in held {
            self.kept.give(which);
        }
    }

    // --- without a card ----------------------------------------------------

    fn fill_softly(&mut self, tex: Raw, own: Option<&soft::Pixels>, patches: &[Patch], clip: Clip) {
        let on = self.here();
        let mut bounds: Option<Rect> = None;
        for p in patches {
            let [x, y, w, h] = Affine(p.out).bounds([0.0, 0.0, 1.0, 1.0]);
            let (x0, y0, x1, y1) = (x.floor() as i32, y.floor() as i32, (x + w).ceil() as i32, (y + h).ceil() as i32);
            let r = Rect::new(x0, y0, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32);
            bounds = Some(bounds.map_or(r, |b| b.union(r)));
        }
        let whole = Rect::new(on.x, on.y, on.w, on.h);
        let Some(b) = bounds.and_then(|b| b.intersection(whole)).and_then(|b| clip.map_or(Some(b), |c| b.intersection(c))) else {
            return;
        };
        let area = [b.x(), b.y(), b.width() as i32, b.height() as i32];
        let Some(mut under) = self.read(area) else { return };
        let mut fill = |tex: Option<&soft::Pixels>| {
            for p in patches {
                soft::fill(&mut under, (area[0], area[1]), (on.x, on.y), p, &self.list.numbers, tex);
            }
        };
        match own {
            Some(p) => fill(Some(p)),
            None => self.store.pixels(tex, |p| fill(p)),
        }
        self.write(area, &under);
    }

    fn pop_softly(&mut self, top: &On, back: &Back) {
        let under = self.here();
        let layer = {
            unsafe { r::SDL_SetRenderTarget(self.sdl, top.raw) };
            let read = read(self.sdl, SDL_Rect { x: 0, y: 0, w: top.w as i32, h: top.h as i32 });
            self.aim();
            read
        };
        let Some(mut layer) = layer else { return };
        if back.blur > 0.1 {
            layer.blur(back.blur);
        }
        let [x, y, w, h] = back.turn.bounds([top.x as f32, top.y as f32, top.w as f32, top.h as f32]);
        let (x0, y0) = ((x.floor() as i32).max(under.x), (y.floor() as i32).max(under.y));
        let (x1, y1) = (((x + w).ceil() as i32).min(under.x + under.w as i32), ((y + h).ceil() as i32).min(under.y + under.h as i32));
        let clip = self.clip.flatten();
        let (x0, y0) = clip.map_or((x0, y0), |c| (x0.max(c.x()), y0.max(c.y())));
        let (x1, y1) = clip.map_or((x1, y1), |c| (x1.min(c.x() + c.width() as i32), y1.min(c.y() + c.height() as i32)));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let area = [x0, y0, x1 - x0, y1 - y0];
        let Some(mut below) = self.read(area) else { return };
        let rows = &self.list.numbers[back.rec as usize..back.rec as usize + 6];
        soft::put(&mut below, (x0, y0), &layer, (top.x, top.y), back, rows);
        self.write(area, &below);
    }

    /// The frame through the glass of a tube, which goes on a picture of its own: no
    /// pixel of it is where it was.
    fn screen(&mut self, rec: u32, spill: f32) {
        self.cut(None);
        let on = self.here();
        if self.card.is_none() {
            let all = [0, 0, on.w as i32, on.h as i32];
            let Some(mut px) = self.read(all) else { return };
            soft::screen(&mut px, &self.list.numbers[rec as usize..rec as usize + 3], spill);
            return self.write(all, &px);
        }
        // The light is made of a copy half the size. It has no detail to lose, and is
        // a quarter of the work.
        let mut lit = (None, on.raw, on.size);
        if spill > 0.0 {
            let half = (on.w.div_ceil(2), on.h.div_ceil(2));
            let (which, raw, size) = self.kept.take(self.sdl, half.0, half.1);
            unsafe { r::SDL_SetRenderTarget(self.sdl, raw) };
            self.blank();
            let (from, to) = ([0.0, 0.0, on.w as f32, on.h as f32], [0.0, 0.0, half.0 as f32, half.1 as f32]);
            self.over(on.raw, on.size, from, to, SDL_BLENDMODE_NONE, None, [1.0; 4]);
            let (blurred, raw, size) = self.blurred(raw, size, half, spill / 2.0);
            self.kept.give(which);
            lit = (Some(blurred), raw, size);
        }
        let Some((glass, state)) = self.card.as_mut().and_then(|c| c.glass(lit.1)) else { return };
        unsafe { r::SDL_SetRenderTarget(self.sdl, glass) };
        let all = [0.0, 0.0, on.w as f32, on.h as f32];
        // What a pixel of the picture is of the light's texture goes along.
        let ink = [rec as f32, 0.5 / lit.2 .0 as f32, 0.5 / lit.2 .1 as f32, 1.0];
        self.over(on.raw, on.size, all, all, SDL_BLENDMODE_NONE, Some(state), ink);
        if let Some(which) = lit.0 {
            self.kept.give(which);
        }
        // What is read back from here on is this.
        self.on[0].raw = glass;
    }

    fn glass_softly(&mut self, patch: &Patch, area: [i32; 4], blur: f32, matrix: Option<u32>) {
        let Some(mut under) = self.read(area) else { return };
        if blur > 0.1 {
            under.blur(blur);
        }
        if let Some(rec) = matrix {
            under.through(&self.list.numbers[rec as usize..rec as usize + 6]);
        }
        let mut p = *patch;
        // As in `glass`, but the patch can say it: the part of the picture that is
        // under the square the shape is in, which is not turned.
        let [x, y, w, h] = Affine(p.out).bounds([0.0, 0.0, 1.0, 1.0]);
        p.uv = [(x - area[0] as f32) / area[2] as f32, (y - area[1] as f32) / area[3] as f32, w / area[2] as f32, h / area[3] as f32];
        let clip = self.clip.flatten();
        self.fill_softly(std::ptr::null_mut(), Some(&under), &[p], clip);
    }

    /// Pixels of what is being drawn on, `area` in the frame's.
    fn read(&self, [x, y, w, h]: [i32; 4]) -> Option<soft::Pixels> {
        let on = self.here();
        read(self.sdl, SDL_Rect { x: x - on.x, y: y - on.y, w, h })
    }

    fn write(&mut self, [x, y, w, h]: [i32; 4], pixels: &soft::Pixels) {
        let on = self.here();
        let (which, raw, _) = self.kept.take(self.sdl, w as u32, h as u32);
        let from = SDL_Rect { x: 0, y: 0, w, h };
        unsafe {
            r::SDL_UpdateTexture(raw, &from, pixels.px.as_ptr().cast(), w * 4);
            r::SDL_SetTextureBlendMode(raw, SDL_BLENDMODE_NONE);
            let from = SDL_FRect { x: 0.0, y: 0.0, w: w as f32, h: h as f32 };
            let to = SDL_FRect { x: (x - on.x) as f32, y: (y - on.y) as f32, w: w as f32, h: h as f32 };
            r::SDL_RenderTexture(self.sdl, raw, &from, &to);
            // Before the picture it came from is written over by the next.
            r::SDL_FlushRenderer(self.sdl);
        }
        self.kept.give(which);
    }
}

fn read(sdl: *mut r::SDL_Renderer, at: SDL_Rect) -> Option<soft::Pixels> {
    // SAFETY: the surface is SDL's, made for us, and freed once.
    unsafe {
        let got = r::SDL_RenderReadPixels(sdl, &at);
        if got.is_null() {
            return None;
        }
        let s = sdl3::surface::Surface::from_ll(got);
        let argb = sdl3::pixels::PixelFormat::ARGB8888;
        let s = if s.pixel_format() == argb { s } else { s.convert_format(argb).ok()? };
        let (w, h) = (s.width() as usize, s.height() as usize);
        let mut px: Vec<[u8; 4]> = Vec::with_capacity(w * h);
        s.with_lock(|bytes| {
            bytes.chunks(s.pitch() as usize).take(h).for_each(|row| px.extend_from_slice(row[..w * 4].as_chunks().0));
        });
        Some(soft::Pixels { w, h, px })
    }
}

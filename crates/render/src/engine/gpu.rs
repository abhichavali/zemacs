//! The graphics card: a device, SDL's renderer on top of it, our shaders, and a
//! finished frame on its way to the window.
//!
//! The renderer is made without a window. Given one, SDL draws to a picture of its
//! own that nobody else may look at, which glass has to, and stretches the last
//! frame over a window that has just changed size, which shows as a shudder while
//! one is dragged. So the frame is a texture of ours, always the size the window
//! is now, and the last step, copying it to the screen, is ours as well.
//!
//! ponytail: shaders are written in Metal's language only, so a card is used on
//! macOS and nowhere else; other systems draw with SDL's renderer and `soft.rs`.
//! SPIR-V, which SDL takes on Linux and Windows, is the way up: `shapes.metal`
//! through a cross-compiler at build time, and authors' shaders with one shipped.

use super::shape::Program;
use super::Raw;
use sdl3::sys::{gpu::*, pixels::SDL_PIXELFORMAT_ARGB8888, properties as props, render as r};
use sdl3::video::Window;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::sync::Mutex;

/// One of our shaders, set up to be drawn with.
pub(super) type State = *mut r::SDL_GPURenderState;

pub(super) struct Card {
    device: *mut SDL_GPUDevice,
    raw: *mut r::SDL_Renderer,
    /// The frame, and how large it is.
    frame: Raw,
    size: (u32, u32),
    /// The same seen through the glass of a tube, in an editor that has one, and
    /// whether that is what this frame ends as. 13 MB, so only then.
    glass: Raw,
    behind: bool,
    source: *mut SDL_GPUShader,
    blur: *mut SDL_GPUShader,
    put: *mut SDL_GPUShader,
    screen: *mut SDL_GPUShader,
    pub(super) shape: State,
    pub(super) smear: State,
    /// One for each layer put back this frame, since each looks at another picture
    /// of what is under it.
    puts: Vec<State>,
    sampler: *mut SDL_GPUSampler,
    /// The numbers of the shapes, on the card, and what they are carried there in.
    numbers: *mut SDL_GPUBuffer,
    carrier: *mut SDL_GPUTransferBuffer,
    room: u32,
    programs: HashMap<u64, Compiled>,
}

/// An author's shader. One state for each place it fills this frame: they have
/// uniforms of their own, and setting those of one already used this frame would
/// send everything before it to the card.
struct Compiled {
    shader: *mut SDL_GPUShader,
    states: Vec<State>,
    used: usize,
}

const FIRST_ROOM: u32 = 64 * 1024;

fn failed(what: &str) -> anyhow::Error {
    anyhow::anyhow!("{what}: {}", sdl3::get_error())
}

impl Card {
    pub(super) fn open(window: &Window) -> anyhow::Result<Self> {
        // SAFETY: every handle is checked before it is used, and `close` frees them
        // in the order that SDL asks for.
        unsafe {
            let device = SDL_CreateGPUDevice(SDL_GPU_SHADERFORMAT_MSL, false, std::ptr::null());
            if device.is_null() {
                return Err(failed("no device"));
            }
            if !SDL_ClaimWindowForGPUDevice(device, window.raw()) {
                let e = failed("the window");
                SDL_DestroyGPUDevice(device);
                return Err(e);
            }
            // The keystroke that is drawn is the last one, and not the one before.
            SDL_SetGPUAllowedFramesInFlight(device, 1);
            let raw = r::SDL_CreateGPURenderer(device, std::ptr::null_mut());
            let mut card = Card {
                device,
                raw,
                frame: std::ptr::null_mut(),
                size: (0, 0),
                glass: std::ptr::null_mut(),
                behind: false,
                source: std::ptr::null_mut(),
                blur: std::ptr::null_mut(),
                put: std::ptr::null_mut(),
                screen: std::ptr::null_mut(),
                shape: std::ptr::null_mut(),
                smear: std::ptr::null_mut(),
                puts: Vec::new(),
                sampler: std::ptr::null_mut(),
                numbers: std::ptr::null_mut(),
                carrier: std::ptr::null_mut(),
                room: 0,
                programs: HashMap::new(),
            };
            if let Err(e) = card.set_up() {
                card.close(window);
                return Err(e);
            }
            plain_colours(window);
            Ok(card)
        }
    }

    unsafe fn set_up(&mut self) -> anyhow::Result<()> {
        if self.raw.is_null() {
            return Err(failed("the renderer"));
        }
        let text = include_str!("shapes.metal");
        for (to, entry, samplers, buffers) in [(0, c"shape", 1, 1), (1, c"blur", 1, 0), (2, c"put", 2, 1), (3, c"screen", 2, 1)] {
            let made = compile(self.device, text, entry, samplers, buffers, 0).map_err(|e| anyhow::anyhow!("{e}"))?;
            *[&mut self.source, &mut self.blur, &mut self.put, &mut self.screen][to] = made;
        }
        let info = SDL_GPUSamplerCreateInfo {
            min_filter: SDL_GPU_FILTER_LINEAR,
            mag_filter: SDL_GPU_FILTER_LINEAR,
            address_mode_u: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
            address_mode_v: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
            address_mode_w: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
            ..Default::default()
        };
        self.sampler = unsafe { SDL_CreateGPUSampler(self.device, &info) };
        self.smear = self.state(self.blur, None, false);
        self.grow(FIRST_ROOM);
        if self.sampler.is_null() || self.smear.is_null() || self.shape.is_null() {
            return Err(failed("the shaders"));
        }
        Ok(())
    }

    pub(super) fn renderer(&self) -> *mut r::SDL_Renderer {
        self.raw
    }

    fn state(&self, shader: *mut SDL_GPUShader, under: Option<*mut SDL_GPUTexture>, numbers: bool) -> State {
        let bound = SDL_GPUTextureSamplerBinding { texture: under.unwrap_or(std::ptr::null_mut()), sampler: self.sampler };
        let info = r::SDL_GPURenderStateCreateInfo {
            fragment_shader: shader,
            num_sampler_bindings: i32::from(under.is_some()),
            sampler_bindings: &bound,
            num_storage_buffers: i32::from(numbers),
            storage_buffers: &self.numbers,
            ..Default::default()
        };
        // SAFETY: SDL copies the lists out of it.
        unsafe { r::SDL_CreateGPURenderState(self.raw, &info) }
    }

    /// Room for this many bytes of numbers. The state that draws shapes names the
    /// buffer, so it is made again with it.
    fn grow(&mut self, bytes: u32) {
        if bytes <= self.room {
            return;
        }
        let bytes = bytes.next_power_of_two();
        unsafe {
            if !self.shape.is_null() {
                r::SDL_DestroyGPURenderState(self.shape);
                SDL_ReleaseGPUBuffer(self.device, self.numbers);
                SDL_ReleaseGPUTransferBuffer(self.device, self.carrier);
            }
            let info = SDL_GPUBufferCreateInfo { usage: SDL_GPU_BUFFERUSAGE_GRAPHICS_STORAGE_READ, size: bytes, ..Default::default() };
            self.numbers = SDL_CreateGPUBuffer(self.device, &info);
            let info = SDL_GPUTransferBufferCreateInfo { usage: SDL_GPU_TRANSFERBUFFERUSAGE_UPLOAD, size: bytes, ..Default::default() };
            self.carrier = SDL_CreateGPUTransferBuffer(self.device, &info);
        }
        self.room = bytes;
        self.shape = self.state(self.source, None, true);
    }

    /// Get ready to draw a frame of `size` whose shapes are `numbers`: they go to
    /// the card before anything that reads them does.
    pub(super) fn begin(&mut self, size: (u32, u32), numbers: &[[f32; 4]]) -> Raw {
        for state in self.puts.drain(..) {
            unsafe { r::SDL_DestroyGPURenderState(state) };
        }
        self.programs.values_mut().for_each(|p| p.used = 0);
        if self.size != size || self.frame.is_null() {
            self.drop_glass();
            unsafe {
                if !self.frame.is_null() {
                    r::SDL_DestroyTexture(self.frame);
                }
            }
            self.size = size;
            self.frame = self.picture();
        } else if !std::mem::take(&mut self.behind) {
            // Not wanted in the last frame either.
            self.drop_glass();
        }
        let bytes = std::mem::size_of_val(numbers) as u32;
        if bytes > 0 {
            self.grow(bytes);
            // SAFETY: the carrier has room for all of them, by the line above.
            unsafe {
                let to = SDL_MapGPUTransferBuffer(self.device, self.carrier, true);
                if !to.is_null() {
                    std::ptr::copy_nonoverlapping(numbers.as_ptr().cast::<u8>(), to.cast(), bytes as usize);
                    SDL_UnmapGPUTransferBuffer(self.device, self.carrier);
                    let work = SDL_AcquireGPUCommandBuffer(self.device);
                    let pass = SDL_BeginGPUCopyPass(work);
                    let from = SDL_GPUTransferBufferLocation { transfer_buffer: self.carrier, offset: 0 };
                    let into = SDL_GPUBufferRegion { buffer: self.numbers, offset: 0, size: bytes };
                    SDL_UploadToGPUBuffer(pass, &from, &into, true);
                    SDL_EndGPUCopyPass(pass);
                    SDL_SubmitGPUCommandBuffer(work);
                }
            }
        }
        self.frame
    }

    /// A picture as large as the frame.
    fn picture(&self) -> Raw {
        let (w, h) = (self.size.0.max(1) as c_int, self.size.1.max(1) as c_int);
        unsafe {
            let raw = r::SDL_CreateTexture(self.raw, SDL_PIXELFORMAT_ARGB8888, r::SDL_TEXTUREACCESS_TARGET, w, h);
            r::SDL_SetTextureBlendMode(raw, sdl3::sys::blendmode::SDL_BLENDMODE_NONE);
            raw
        }
    }

    fn drop_glass(&mut self) {
        self.behind = false;
        if !self.glass.is_null() {
            unsafe { r::SDL_DestroyTexture(self.glass) };
            self.glass = std::ptr::null_mut();
        }
    }

    /// What the frame is to be drawn on once more, and with what, `lit` being the
    /// light that spills from it. The window is shown this one.
    pub(super) fn glass(&mut self, lit: Raw) -> Option<(Raw, State)> {
        if self.glass.is_null() {
            self.glass = self.picture();
        }
        let state = self.state(self.screen, Some(texture_of(lit)), true);
        if self.glass.is_null() || state.is_null() {
            return None;
        }
        self.puts.push(state);
        self.behind = true;
        Some((self.glass, state))
    }

    /// The state that puts a layer back, looking at `under` for what is there.
    pub(super) fn putting(&mut self, under: Raw) -> State {
        let state = self.state(self.put, Some(texture_of(under)), true);
        self.puts.push(state);
        state
    }

    /// Compile an author's shader and keep it under `id`. The error is what the
    /// compiler said, with lines counted as the author has them.
    ///
    /// ponytail: in Metal's language, as our own are, so a Mac's card is the only one
    /// there is. Vulkan and Direct3D take SPIR-V, which SDL_shadercross makes out of
    /// HLSL; that is the way up, for `shapes.metal` and for these.
    pub(super) fn compile(&mut self, id: u64, source: &str) -> Result<(), String> {
        let (before, after) = (include_str!("author.metal"), include_str!("author_end.metal"));
        let whole = format!("{before}\n#line 1 \"shader\"\n{source}\n#line 1 \"end\"\n{after}");
        let shader = compile(self.device, &whole, c"main0", 1, 0, 1)?;
        self.programs.insert(id, Compiled { shader, states: Vec::new(), used: 0 });
        Ok(())
    }

    pub(super) fn has(&self, id: u64) -> bool {
        self.programs.contains_key(&id)
    }

    pub(super) fn programs(&self) -> usize {
        self.programs.len()
    }

    /// Let go of the shaders nobody has asked for.
    pub(super) fn keep_programs(&mut self, wanted: impl Fn(u64) -> bool) {
        let gone: Vec<u64> = self.programs.keys().copied().filter(|id| !wanted(*id)).collect();
        for id in gone {
            if let Some(p) = self.programs.remove(&id) {
                p.free(self.device);
            }
        }
    }

    pub(super) fn program(&mut self, p: &Program) -> Option<State> {
        let raw = self.raw;
        let c = self.programs.get_mut(&p.id)?;
        if c.used == c.states.len() {
            let info = r::SDL_GPURenderStateCreateInfo { fragment_shader: c.shader, ..Default::default() };
            let state = unsafe { r::SDL_CreateGPURenderState(raw, &info) };
            if state.is_null() {
                return None;
            }
            c.states.push(state);
        }
        let state = c.states[c.used];
        c.used += 1;
        unsafe {
            r::SDL_SetGPURenderStateFragmentUniforms(state, 0, p.uniforms.as_ptr().cast(), std::mem::size_of_val(&p.uniforms[..]) as u32);
        }
        Some(state)
    }

    /// Send the frame that has been drawn to the card, and the picture that makes
    /// to the window. Waits for the display to be ready for it.
    pub(super) fn show(&mut self, window: &Window) {
        unsafe {
            // Without a window all this does is send off what is waiting.
            r::SDL_RenderPresent(self.raw);
            if self.frame.is_null() {
                return;
            }
            let work = SDL_AcquireGPUCommandBuffer(self.device);
            if work.is_null() {
                return;
            }
            let (mut screen, mut w, mut h) = (std::ptr::null_mut(), 0, 0);
            // No screen is a window that is minimised, and not an error.
            if SDL_WaitAndAcquireGPUSwapchainTexture(work, window.raw(), &mut screen, &mut w, &mut h) && !screen.is_null() {
                // Pixel for pixel, also in the frame or two of a resize in which the
                // screen's picture is not yet the size the window says it is.
                let (w, h) = (w.min(self.size.0), h.min(self.size.1));
                let info = SDL_GPUBlitInfo {
                    source: SDL_GPUBlitRegion { texture: texture_of(if self.behind { self.glass } else { self.frame }), w, h, ..Default::default() },
                    destination: SDL_GPUBlitRegion { texture: screen, w, h, ..Default::default() },
                    load_op: SDL_GPU_LOADOP_CLEAR,
                    filter: SDL_GPU_FILTER_NEAREST,
                    ..Default::default()
                };
                SDL_BlitGPUTexture(work, &info);
            }
            SDL_SubmitGPUCommandBuffer(work);
        }
    }

    pub(super) fn close(mut self, window: &Window) {
        unsafe {
            SDL_WaitForGPUIdle(self.device);
            for state in self.puts.drain(..).chain([self.shape, self.smear]).filter(|s| !s.is_null()) {
                r::SDL_DestroyGPURenderState(state);
            }
            for (_, p) in self.programs.drain() {
                p.free(self.device);
            }
            for shader in [self.source, self.blur, self.put, self.screen] {
                if !shader.is_null() {
                    SDL_ReleaseGPUShader(self.device, shader);
                }
            }
            if !self.numbers.is_null() {
                SDL_ReleaseGPUBuffer(self.device, self.numbers);
                SDL_ReleaseGPUTransferBuffer(self.device, self.carrier);
            }
            if !self.sampler.is_null() {
                SDL_ReleaseGPUSampler(self.device, self.sampler);
            }
            if !self.raw.is_null() {
                r::SDL_DestroyRenderer(self.raw);
            }
            SDL_ReleaseWindowFromGPUDevice(self.device, window.raw());
            SDL_DestroyGPUDevice(self.device);
        }
    }
}

impl Compiled {
    fn free(self, device: *mut SDL_GPUDevice) {
        unsafe {
            for state in self.states {
                r::SDL_DestroyGPURenderState(state);
            }
            SDL_ReleaseGPUShader(device, self.shader);
        }
    }
}

/// The card's own texture behind one of the renderer's.
fn texture_of(raw: Raw) -> *mut SDL_GPUTexture {
    unsafe {
        let known = r::SDL_GetTextureProperties(raw);
        props::SDL_GetPointerProperty(known, r::SDL_PROP_TEXTURE_GPU_TEXTURE_POINTER, std::ptr::null_mut()).cast()
    }
}

/// What SDL says in its log while something is compiled. It is the only place it
/// says what is wrong with a shader.
static SAID: Mutex<Option<String>> = Mutex::new(None);

fn compile(device: *mut SDL_GPUDevice, source: &str, entry: &CStr, samplers: u32, buffers: u32, uniforms: u32) -> Result<*mut SDL_GPUShader, String> {
    use sdl3::sys::log::*;
    unsafe extern "C" fn listen(_: *mut c_void, _: c_int, _: SDL_LogPriority, text: *const c_char) {
        let text = unsafe { CStr::from_ptr(text) }.to_string_lossy();
        if let Some(said) = SAID.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            said.push_str(&text);
        }
    }
    *SAID.lock().unwrap_or_else(|e| e.into_inner()) = Some(String::new());
    let info = SDL_GPUShaderCreateInfo {
        code_size: source.len(),
        code: source.as_ptr(),
        entrypoint: entry.as_ptr(),
        format: SDL_GPU_SHADERFORMAT_MSL,
        stage: SDL_GPU_SHADERSTAGE_FRAGMENT,
        num_samplers: samplers,
        num_storage_buffers: buffers,
        num_uniform_buffers: uniforms,
        ..Default::default()
    };
    let shader = unsafe {
        let (mut was, mut with) = (None, std::ptr::null_mut());
        SDL_GetLogOutputFunction(&mut was, &mut with);
        SDL_SetLogOutputFunction(Some(listen), std::ptr::null_mut());
        let shader = SDL_CreateGPUShader(device, &info);
        SDL_SetLogOutputFunction(was, with);
        shader
    };
    let said = SAID.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
    match shader.is_null() {
        false => Ok(shader),
        true if said.is_empty() => Err(sdl3::get_error().to_string()),
        true => Err(said),
    }
}

/// Show colours as SDL's own Metal renderer does, which is as the display has
/// them. SDL's GPU interface marks a window's as sRGB, and on a display with more
/// colours than that every theme would come out paler than it was.
#[cfg(target_os = "macos")]
fn plain_colours(window: &Window) {
    #[link(name = "objc")]
    unsafe extern "C" {
        fn sel_registerName(name: *const c_char) -> *const c_void;
        fn objc_msgSend();
    }
    type Ask = unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void;
    type Tell = unsafe extern "C" fn(*mut c_void, *const c_void, *mut c_void);
    // SAFETY: messages every one of these objects answers, on the main thread, and
    // to nil all of them are nothing.
    unsafe {
        let send = objc_msgSend as *const c_void;
        let ask = |o: *mut c_void, name: &CStr| std::mem::transmute::<*const c_void, Ask>(send)(o, sel_registerName(name.as_ptr()));
        let known = sdl3::sys::video::SDL_GetWindowProperties(window.raw());
        let ns = props::SDL_GetPointerProperty(known, sdl3::sys::video::SDL_PROP_WINDOW_COCOA_WINDOW_POINTER, std::ptr::null_mut());
        // SDL draws in a view of its own, the last one in the window's.
        let layer = ask(ask(ask(ask(ns, c"contentView"), c"subviews"), c"lastObject"), c"layer");
        if !layer.is_null() {
            std::mem::transmute::<*const c_void, Tell>(send)(layer, sel_registerName(c"setColorspace:".as_ptr()), std::ptr::null_mut());
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn plain_colours(_: &Window) {}

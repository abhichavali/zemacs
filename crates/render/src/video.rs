//! A film, over the whole of a pane or among a document's text: the picture as
//! large as its place holds, black round it, and over its foot the time and how
//! far through it is.
//!
//! The pictures come from the app beside the editor, as a terminal's grid does,
//! already decoded. All that is done here for each is an upload into the one
//! texture the film has, and only of a picture that is not in it yet: a frame
//! drawn because somebody typed in the pane beside it uploads nothing.
//!
//! ponytail: an upload is a copy, 1.9 ms of the main thread for a picture of
//! 1080p and 6.6 for one of 4K, which is a third of a frame at sixty a second.
//! SDL can draw the decoder's own surface where it lies
//! (`SDL_PROP_TEXTURE_CREATE_METAL_PIXELBUFFER_POINTER`), a texture a picture;
//! that is the way out if 4K at sixty ever drops any.

use super::*;
use sdl3::render::FRect;
use sdl3::sys;
use zemacs_core::video::clock;
use zemacs_core::{Room, Video};
use zemacs_video::Frame;

/// Alpha of the strip the time is written on.
const STRIP_ALPHA: u8 = 150;

const INK: Color = Color::RGB(235, 235, 235);

/// Where a film was drawn, for whoever asks what is on screen and what the
/// pointer is on.
#[derive(Clone, Copy)]
pub struct Placed {
    /// `zemacs_core::Video::id`.
    pub film: u64,
    window: zemacs_core::frame::WindowId,
    place: Area,
    /// What of the pane it may be drawn in: scrolled half away, it is cut here.
    clip: Area,
}

/// The texture a film's pictures go into, and which one is in it.
pub(crate) struct Reel {
    texture: Texture<'static>,
    size: (u32, u32),
    serial: u64,
}

/// The largest rectangle shaped like `size` in the middle of `area`.
pub(crate) fn fit(area: Area, size: (u32, u32)) -> Area {
    let (sw, sh) = (i64::from(size.0.max(1)), i64::from(size.1.max(1)));
    let (aw, ah) = (i64::from(area.w.max(0)), i64::from(area.h.max(0)));
    let (w, h) = match aw * sh <= ah * sw {
        true => (aw, (aw * sh + sw / 2) / sw),
        false => ((ah * sw + sh / 2) / sh, ah),
    };
    let (w, h) = (w as i32, h as i32);
    Area { x: area.x + (area.w - w) / 2, y: area.y + (area.h - h) / 2, w, h }
}

/// Where the parts of the strip go: see [`Renderer::strip`].
struct Strip {
    all: Area,
    left: String,
    right: String,
    /// Empty when the pane is too narrow for one beside the time.
    bar: Area,
}

/// The pane's part above its modeline, all of it: a film has no margin.
pub(crate) fn screen(pane: Area, status_h: i32) -> Area {
    Area { h: (pane.h.max(0) - modeline_rect(pane, status_h).h).max(0), ..pane }
}

impl Renderer {
    /// What the panes of this frame have for the films among their text, added to
    /// what `rooms` says of the same buffers in the frames before it.
    pub fn film_rooms(&self, editor: &Editor, frame_index: usize, rooms: &mut HashMap<BufferId, Room>) {
        let Some(frame) = editor.frames.get(frame_index) else { return };
        let set = &editor.settings;
        let (density, status_h) = (dpi_scale(&self.canvas), modeline_h(self.line_h, set));
        for p in frame.panes(self.content_area()) {
            let Some(w) = frame.window(p.window) else { continue };
            let Some(buf) = editor.buffer_by_id(w.buffer).filter(|b| b.has_films()) else { continue };
            let zoom = w.zoom.max(100);
            let (cell_w, line_h) = (scaled(self.cell_w, zoom), scaled(self.line_h, zoom));
            let doc = doc_rect(area_of(p.rect), status_h, measure_px(buf, set, cell_w));
            // In whole cells, or it would wrap; and two lines less than there are,
            // for the end of the text that asks for it, over it, and one below.
            let width = visible_cols(doc.w - gutter_w(buf, set, cell_w), cell_w) as i32 * cell_w;
            let here = Room { width, height: doc.h - 2 * line_h, cell_w, density };
            rooms.entry(w.buffer).and_modify(|r| *r = r.and(here)).or_insert(here);
        }
    }

    /// A film among the text, its top left corner `at`.
    pub(crate) fn draw_film(
        &mut self,
        editor: &Editor,
        film: &zemacs_core::Film,
        window: zemacs_core::frame::WindowId,
        at: (i32, i32),
        clip: Area,
    ) {
        let place = Area { x: at.0, y: at.1, w: film.size.0 as i32, h: film.size.1 as i32 };
        self.draw_video(editor, &film.video, window, place, clip);
    }

    pub(crate) fn draw_video(
        &mut self,
        editor: &Editor,
        video: &Video,
        window: zemacs_core::frame::WindowId,
        place: Area,
        clip: Area,
    ) {
        if meet(place, clip).is_none() {
            return;
        }
        self.placed.push(Placed { film: video.id, window, place, clip });
        self.fill(place.x, place.y, place.w, place.h, Color::RGB(0, 0, 0));
        if let Some(i) = self.pictures.iter().position(|(id, _)| *id == video.id) {
            let picture = self.pictures[i].1.clone();
            self.draw_picture(video.id, &picture, video.size, place);
        }
        if video.controls(editor.settings.video_controls) {
            self.draw_controls(editor, video, place);
        }
    }

    /// Every film the last frame drew.
    pub fn placed(&self) -> &[Placed] {
        &self.placed
    }

    fn draw_picture(&mut self, film: u64, frame: &Frame, shown: (u32, u32), area: Area) {
        let size = (frame.width, frame.height);
        if self.films.get(&film).is_none_or(|f| f.size != size) {
            let Some(texture) = self.film_texture(size) else { return };
            self.films.insert(film, Reel { texture, size, serial: 0 });
        }
        let Some(film) = self.films.get_mut(&film) else { return };
        if film.serial != frame.serial {
            // SAFETY: the two planes are whole for as long as the closure runs,
            // and the texture was made for a picture of this size.
            let uploaded = frame.with_planes(|p| unsafe {
                sys::render::SDL_UpdateNVTexture(
                    film.texture.raw(),
                    std::ptr::null(),
                    p.y.as_ptr(),
                    p.y_pitch as i32,
                    p.uv.as_ptr(),
                    p.uv_pitch as i32,
                )
            });
            if uploaded == Some(true) {
                film.serial = frame.serial;
            }
        }
        let turned = frame.degrees % 180 == 90;
        let to = fit(area, match shown {
            (0, _) | (_, 0) if turned => (size.1, size.0),
            (0, _) | (_, 0) => size,
            known => known,
        });
        if to.w <= 0 || to.h <= 0 {
            return;
        }
        // SDL turns the rectangle it is given about its middle, so one lying on
        // its side is given as it lies.
        let (w, h) = if turned { (to.h, to.w) } else { (to.w, to.h) };
        let (x, y) = (to.x as f32 + (to.w - w) as f32 / 2.0, to.y as f32 + (to.h - h) as f32 / 2.0);
        let at = FRect::new(x, y, w as f32, h as f32);
        let _ = match frame.degrees {
            0 => self.canvas.copy(&film.texture, None, at),
            d => self.canvas.copy_ex(&film.texture, None, at, f64::from(d), None, false, false),
        };
        self.mark([TAG_FILM, pack(to.x, to.y), pack(to.w, to.h), frame.serial]);
        self.draws += 1;
    }

    /// A texture for pictures of this size, told which colours its bytes mean:
    /// SDL takes unmarked ones for the standard-definition kind, and every red
    /// comes out orange.
    fn film_texture(&self, size: (u32, u32)) -> Option<Texture<'static>> {
        use sys::render as r;
        // SAFETY: the properties are ours until destroyed, and the texture is
        // wrapped, and so freed, exactly once.
        unsafe {
            let props = sys::properties::SDL_CreateProperties();
            for (name, value) in [
                (r::SDL_PROP_TEXTURE_CREATE_FORMAT_NUMBER, sys::pixels::SDL_PIXELFORMAT_NV12.0 as i64),
                (r::SDL_PROP_TEXTURE_CREATE_COLORSPACE_NUMBER, sys::pixels::SDL_COLORSPACE_BT709_LIMITED.0 as i64),
                (r::SDL_PROP_TEXTURE_CREATE_ACCESS_NUMBER, r::SDL_TEXTUREACCESS_STREAMING.0 as i64),
                (r::SDL_PROP_TEXTURE_CREATE_WIDTH_NUMBER, i64::from(size.0)),
                (r::SDL_PROP_TEXTURE_CREATE_HEIGHT_NUMBER, i64::from(size.1)),
            ] {
                sys::properties::SDL_SetNumberProperty(props, name, value);
            }
            let raw = r::SDL_CreateTextureWithProperties(self.canvas.raw(), props);
            sys::properties::SDL_DestroyProperties(props);
            (!raw.is_null()).then(|| self.textures.raw_create_texture(raw))
        }
    }

    /// What the strip along the foot of `area` says, and where: the time on the
    /// left, whatever is not as usual on the right, the bar between them.
    fn strip(&self, editor: &Editor, video: &Video, area: Area) -> Strip {
        let h = (self.line_h + 2 * PADV).min(area.h);
        let all = Area { x: area.x, y: area.y + area.h - h, w: area.w, h };
        let left = match video.duration {
            0 => clock(video.position),
            d => format!("{} / {}", clock(video.position), clock(d)),
        };
        let mut right = Vec::new();
        if video.speed != 100 {
            right.push(format!("{}×", f64::from(video.speed) / 100.0));
        }
        match (editor.settings.video_muted, editor.settings.video_volume) {
            (true, _) => right.push("muted".into()),
            (_, 100) => {}
            (_, v) => right.push(format!("vol {v}")),
        }
        let right = right.join("  ");
        // Two cells for the sign, one between everything.
        let from = all.x + PAD + (3 + str_cells(&left) as i32 + 1) * self.cell_w;
        let gap = if right.is_empty() { 0 } else { str_cells(&right) as i32 + 1 };
        let to = all.x + all.w - PAD - gap * self.cell_w;
        let thick = (self.line_h / 6).max(2);
        let w = if to - from >= 4 * self.cell_w { to - from } else { 0 };
        Strip { all, left, right, bar: Area { x: from, y: all.y + (h - thick) / 2, w, h: thick } }
    }

    fn draw_controls(&mut self, editor: &Editor, video: &Video, area: Area) {
        let Strip { all, left, right, bar } = self.strip(editor, video, area);
        self.fill(all.x, all.y, all.w, all.h, Color::RGBA(0, 0, 0, STRIP_ALPHA));
        self.draw_sign(video.playing, Area { x: all.x + PAD, w: 2 * self.cell_w, ..all });
        self.draw_str(&left, all.x + PAD + 3 * self.cell_w, all.y + PADV, INK);
        self.draw_right(&right, all.x + all.w - PAD, all.y + PADV, INK);
        let done = (i64::from(bar.w) * video.position as i64 / video.duration.max(1) as i64) as i32;
        self.fill(bar.x, bar.y, bar.w, bar.h, Color::RGBA(255, 255, 255, 70));
        if video.duration > 0 {
            self.fill(bar.x, bar.y, done.min(bar.w), bar.h, rgb(accent(editor)));
        }
    }

    /// What a press would do, as every player has it: a triangle while it stands
    /// still, two bars while it plays. Drawn, since a font may have neither or
    /// set them in a colour of its own.
    fn draw_sign(&mut self, playing: bool, a: Area) {
        let side = (a.h * 2 / 5).max(6);
        let (x, y) = (a.x + (a.w - side) / 2, a.y + (a.h - side) / 2);
        if !playing {
            for i in 0..side {
                self.fill(x, y + i, 2 * (i + 1).min(side - i), 1, INK);
            }
        } else {
            let w = (side / 3).max(2);
            self.fill(x, y, w, side, INK);
            self.fill(x + side - w, y, w, side, INK);
        }
    }

    /// The film under the pointer, and the moment that place is: `None` for the
    /// picture, and for a place on the bar how far through.
    pub fn video_at(
        &self,
        editor: &Editor,
        frame_index: usize,
        x: i32,
        y: i32,
    ) -> Option<(u64, Option<u64>)> {
        let within = |a: Area| x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h;
        // Of a film drawn under a floating window it is the window that is there.
        let window = editor.frames.get(frame_index)?.pane_at(self.content_area(), x, y)?.window;
        let s = self.placed.iter().rfind(|s| s.window == window && within(s.place) && within(s.clip))?;
        let video = editor.videos().find(|v| v.id == s.film)?;
        let Strip { all, bar, .. } = self.strip(editor, video, s.place);
        let on_bar = video.controls(editor.settings.video_controls) && y >= all.y && within(Area { y: all.y, h: all.h, ..bar });
        Some((s.film, on_bar.then(|| video.duration * (x - bar.x) as u64 / bar.w.max(1) as u64)))
    }
}

/// What two rectangles share, if anything.
fn meet(a: Area, b: Area) -> Option<Area> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (w, h) = ((a.x + a.w).min(b.x + b.w) - x, (a.y + a.h).min(b.y + b.h) - y);
    (w > 0 && h > 0).then_some(Area { x, y, w, h })
}
